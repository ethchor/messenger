import SwiftUI

/// Changes one of our messages: every line of it, as it was typed.
struct EditMessageSheet: View {
    @Environment(\.dismiss) private var dismiss
    private let before: String
    let onSave: (String) -> Void
    @State private var text: String
    @State private var selecting = false
    @FocusState private var typing: Bool

    init(message: MessageView, onSave: @escaping (String) -> Void) {
        self.init(text: message.text, onSave: onSave)
    }

    init(text: String, onSave: @escaping (String) -> Void) {
        before = text
        self.onSave = onSave
        _text = State(initialValue: text)
    }

    /// What there is to save.
    private var changed: String? {
        let new = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return new.isEmpty || new == before ? nil : new
    }

    var body: some View {
        VStack(spacing: 14) {
            HStack {
                Text("Edit message").font(.display(22))
                Spacer()
                if selecting { FormatMenu().frame(height: 28) }
                Button("Cancel") { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 4)
            TextField("Message", text: $text, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...10)
                .focused($typing)
                .selectsWords($selecting)
                .onSubmit(save)
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .background(Palette.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Kit.cardLine))
            Button(action: save) {
                Text("Save")
                    .font(.system(size: 17, weight: .bold))
                    .foregroundStyle(changed == nil ? Palette.secondary : Palette.ink)
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .background(changed == nil ? Palette.line : Palette.marigold, in: Capsule())
            }
            .buttonStyle(PressScale())
            .disabled(changed == nil)
            .keyboardShortcut(.return, modifiers: .command)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 20)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Palette.home.ignoresSafeArea())
        .onAppear { typing = true }
        #if os(iOS)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(minWidth: 420, minHeight: 240)
        #endif
    }

    private func save() {
        guard let changed else { return }
        onSave(changed)
        dismiss()
    }
}
