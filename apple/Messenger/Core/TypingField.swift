import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The text field someone is typing in, asked directly for what's selected in
/// it. SwiftUI has its own way from iOS 18 on, but it crashes now and then:
/// when the text is cleared, or typed in Japanese.
@MainActor
enum TypingField {
    /// Whether words are selected in it.
    static var selects: Bool { selection != nil }

    #if os(iOS)
    /// Puts marks around what's selected, or takes them away if they're there.
    static func mark(_ mark: TextMark) {
        guard let field = current, let selection, let written = whole(field),
              let change = markSelection(text: written, start: selection.start, end: selection.end, mark: mark),
              let place = range(change.start, change.end, in: field)
        else { return }
        field.replace(place, withText: change.text)
        field.selectedTextRange = range(change.selectStart, change.selectEnd, in: field)
        // Not every field says so by itself when its text is changed for it.
        if let view = field as? UITextView {
            view.delegate?.textViewDidChange?(view)
        } else if let line = field as? UITextField {
            line.sendActions(for: .editingChanged)
        }
    }

    /// The window that's being used.
    static var window: UIWindow? {
        let windows = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }
        return windows.first(where: \.isKeyWindow) ?? windows.first
    }

    /// Puts the cursor in the field that's there in the window. SwiftUI does
    /// that too, but only once a card over the field has gone.
    static func type(in place: CGRect) {
        guard let window else { return }
        field(at: CGPoint(x: place.midX, y: place.midY), under: window)?.becomeFirstResponder()
    }

    private static func field(at point: CGPoint, under view: UIView) -> UIView? {
        if view is UITextInput, view.canBecomeFirstResponder, view.convert(view.bounds, to: nil).contains(point) { return view }
        for inner in view.subviews {
            if let found = field(at: point, under: inner) { return found }
        }
        return nil
    }

    fileprivate static weak var found: UIResponder?

    private static var current: (UIResponder & UITextInput)? {
        found = nil
        // Without a target it goes to whatever has the keyboard.
        UIApplication.shared.sendAction(#selector(UIResponder.sayWhoIsTyping), to: nil, from: nil, for: nil)
        return found as? (UIResponder & UITextInput)
    }

    /// In UTF-16 units. Not while a word is still being put together, as in Japanese.
    private static var selection: (start: UInt32, end: UInt32)? {
        guard let field = current, field.markedTextRange == nil, let selected = field.selectedTextRange, !selected.isEmpty else { return nil }
        let start = field.offset(from: field.beginningOfDocument, to: selected.start)
        let end = field.offset(from: field.beginningOfDocument, to: selected.end)
        return (UInt32(clamping: start), UInt32(clamping: end))
    }

    private static func whole(_ field: UITextInput) -> String? {
        field.textRange(from: field.beginningOfDocument, to: field.endOfDocument).flatMap { field.text(in: $0) }
    }

    private static func range(_ start: UInt32, _ end: UInt32, in field: UITextInput) -> UITextRange? {
        guard let from = field.position(from: field.beginningOfDocument, offset: Int(start)),
              let to = field.position(from: field.beginningOfDocument, offset: Int(end))
        else { return nil }
        return field.textRange(from: from, to: to)
    }
    #else
    /// Puts marks around what's selected, or takes them away if they're there.
    static func mark(_ mark: TextMark) {
        guard let field = current, let selection,
              let change = markSelection(text: field.string, start: selection.start, end: selection.end, mark: mark)
        else { return }
        field.insertText(change.text, replacementRange: NSRange(location: Int(change.start), length: Int(change.end - change.start)))
        field.setSelectedRange(NSRange(location: Int(change.selectStart), length: Int(change.selectEnd - change.selectStart)))
    }

    private static var current: NSTextView? {
        NSApp.keyWindow?.firstResponder as? NSTextView
    }

    /// In UTF-16 units. Not while a word is still being put together, as in Japanese.
    private static var selection: (start: UInt32, end: UInt32)? {
        guard let field = current, !field.hasMarkedText() else { return nil }
        let selected = field.selectedRange()
        guard selected.location != NSNotFound, selected.length > 0 else { return nil }
        return (UInt32(clamping: selected.location), UInt32(clamping: selected.location + selected.length))
    }
    #endif
}

#if os(iOS)
extension UIResponder {
    @objc fileprivate func sayWhoIsTyping() { TypingField.found = self }
}
#endif

/// On a message's text field: knows when words are selected in it, and tells
/// the Format menu that this is a message.
private struct SelectsWords: ViewModifier {
    @Binding var selecting: Bool
    @FocusState private var typing: Bool

    func body(content: Content) -> some View {
        content
            .focused($typing)
            .focusedValue(\.typesMessage, true)
            .task(id: typing) {
                // Fields don't say when their selection changes, so they're
                // asked, and only while someone types.
                while typing, !Task.isCancelled {
                    let now = TypingField.selects
                    if selecting != now { selecting = now }
                    try? await Task.sleep(for: .milliseconds(200))
                }
                if !typing, selecting { selecting = false }
            }
    }
}

extension View {
    /// Keeps `selecting` true while words are selected in this message's text field.
    func selectsWords(_ selecting: Binding<Bool>) -> some View {
        modifier(SelectsWords(selecting: selecting))
    }
}

private struct TypesMessage: FocusedValueKey {
    typealias Value = Bool
}

extension FocusedValues {
    /// Set while the cursor is in a message's text field.
    var typesMessage: Bool? {
        get { self[TypesMessage.self] }
        set { self[TypesMessage.self] = newValue }
    }
}

extension TextMark {
    static let all: [TextMark] = [.bold, .italic, .strike, .code]

    var label: String {
        switch self {
        case .bold: "Bold"
        case .italic: "Italic"
        case .strike: "Strikethrough"
        case .code: "Code"
        }
    }

    var symbol: String {
        switch self {
        case .bold: "bold"
        case .italic: "italic"
        case .strike: "strikethrough"
        case .code: "chevron.left.forwardslash.chevron.right"
        }
    }

    /// The same keys as in Slack.
    fileprivate var shortcut: KeyboardShortcut {
        switch self {
        case .bold: KeyboardShortcut("b")
        case .italic: KeyboardShortcut("i")
        case .strike: KeyboardShortcut("x", modifiers: [.command, .shift])
        case .code: KeyboardShortcut("c", modifiers: [.command, .shift])
        }
    }
}

/// Takes the place of "+" while words are selected: makes them bold and the like.
struct FormatMenu: View {
    var body: some View {
        Menu {
            ForEach(TextMark.all, id: \.self) { mark in
                Button(mark.label, systemImage: mark.symbol) { TypingField.mark(mark) }
            }
        } label: {
            Image(systemName: "textformat")
                .font(.system(size: 18, weight: .semibold))
                .frame(width: 46, height: 46)
                .overlay(Circle().strokeBorder(Color.secondary.opacity(0.6), lineWidth: 1.5))
                .contentShape(Circle())
        }
        .menuStyle(.button)
        .buttonStyle(PressScale())
        .menuIndicator(.hidden)
        .foregroundStyle(.primary)
        .fixedSize()
        .accessibilityLabel("Format")
    }
}

/// The Format menu, for the message being typed: the Mac's menu bar, and the
/// keys on an iPad's keyboard.
struct FormatCommands: Commands {
    @FocusedValue(\.typesMessage) private var typesMessage

    var body: some Commands {
        CommandMenu("Format") {
            ForEach(TextMark.all, id: \.self) { mark in
                Button(mark.label) { TypingField.mark(mark) }
                    .keyboardShortcut(mark.shortcut)
                    .disabled(typesMessage != true)
            }
        }
    }
}
