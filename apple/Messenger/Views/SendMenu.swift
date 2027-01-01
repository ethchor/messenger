import SwiftUI

// The button that sends, and the other ways to send in a menu over it once
// it's held. It isn't Apple's menu: that one puts the keyboard away, and the
// text box goes down with it. The Android app has the same (SendMenu.kt).

/// The other ways to send a message.
struct SendMenu {
    let silently: () -> Void
    /// At this time. Nil where nothing can wait: files, and in vanish mode.
    let later: ((Int64) -> Void)?
    /// In a thread: the reply shows in the chat too. Nil elsewhere.
    var alsoInChat: Binding<Bool>?
}

/// What the held button offers. The page shows it, over everything: what's
/// under it stays as it is, the keyboard too.
@MainActor
@Observable
final class SendChoices {
    struct Choice: Identifiable {
        let title: String
        let symbol: String
        let action: () -> Void

        var id: String { title }

        init(_ title: String, _ symbol: String, action: @escaping () -> Void) {
            (self.title, self.symbol, self.action) = (title, symbol, action)
        }
    }

    private(set) var all: [Choice] = []
    private(set) var isOpen = false
    /// The choice under the finger that held the button and is still down.
    private(set) var pointed: Int?
    /// The button, in the window.
    private var button = CGRect.zero

    static let width: CGFloat = 262
    static let row: CGFloat = 43
    static let edge: CGFloat = 8

    /// The menu, in the window: over the button, ending where that ends.
    var place: CGRect {
        let height = CGFloat(all.count) * Self.row + 2 * Self.edge
        return CGRect(x: button.maxX - Self.width, y: button.minY - 14 - height, width: Self.width, height: height)
    }

    func open(_ choices: [Choice], over button: CGRect) {
        guard !choices.isEmpty else { return }
        (all, self.button, pointed) = (choices, button, nil)
        isOpen = true
    }

    func close() {
        isOpen = false
        pointed = nil
    }

    func choose(_ index: Int) {
        guard isOpen, all.indices.contains(index) else { return }
        close()
        all[index].action()
    }

    /// The finger that held the button goes on to one of them, and is let go there.
    func point(at finger: CGPoint) {
        guard isOpen else { return }
        let under = place.contains(finger) ? Int((finger.y - place.minY - Self.edge) / Self.row) : -1
        let now = all.indices.contains(under) ? under : nil
        if pointed != now { pointed = now }
    }

    func letGo() {
        if let pointed { choose(pointed) }
    }
}

extension View {
    /// Goes around a page with a composer: the menu of its send button.
    func sendChoices(_ choices: SendChoices) -> some View {
        overlay { SendChoicesMenu(choices: choices) }
    }
}

private struct SendChoicesMenu: View {
    let choices: SendChoices
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        GeometryReader { page in
            let corner = page.frame(in: .global).origin
            ZStack(alignment: .topLeading) {
                if choices.isOpen {
                    // A touch anywhere else only puts it away.
                    Color.clear
                        .contentShape(Rectangle())
                        .gesture(DragGesture(minimumDistance: 0).onEnded { _ in choices.close() })
                        .accessibilityHidden(true)
                    card
                        .offset(x: choices.place.minX - corner.x, y: choices.place.minY - corner.y)
                        .transition(.asymmetric(
                            insertion: .scale(scale: 0.4, anchor: anchor(in: page.size, from: corner)).combined(with: .opacity),
                            removal: .opacity
                        ))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .ignoresSafeArea()
        .animation(.spring(duration: 0.26, bounce: 0.24), value: choices.isOpen)
        .sensoryFeedback(.selection, trigger: choices.pointed) { _, now in now != nil }
    }

    /// It grows out of the button.
    private func anchor(in page: CGSize, from corner: CGPoint) -> UnitPoint {
        // The offset doesn't move the frame it's laid out in.
        let place = choices.place
        return UnitPoint(x: (place.maxX - corner.x) / max(1, place.width), y: (place.maxY - corner.y) / max(1, place.height))
    }

    private var dark: Bool { scheme == .dark }

    private var card: some View {
        let shape = RoundedRectangle(cornerRadius: 24, style: .continuous)
        return VStack(spacing: 0) {
            ForEach(Array(choices.all.enumerated()), id: \.element.id) { index, choice in
                Button { choices.choose(index) } label: {
                    HStack(spacing: 13) {
                        Image(systemName: choice.symbol).font(.system(size: 18)).frame(width: 22)
                        Text(choice.title).font(.system(size: 16.5))
                        Spacer(minLength: 0)
                    }
                    .foregroundStyle(dark ? Color(rgb: 0xF3F2EE) : Palette.ink)
                    .padding(.horizontal, 18)
                    .frame(height: SendChoices.row)
                    .contentShape(Rectangle())
                }
                .buttonStyle(Lit(on: choices.pointed == index, color: dark ? .white.opacity(0.12) : .black.opacity(0.07)))
            }
        }
        .padding(.vertical, SendChoices.edge)
        .frame(width: SendChoices.width)
        // Not see-through: the words under it would be in the way.
        .background(dark ? Color(rgb: 0x38383D) : .white, in: shape)
        .clipShape(shape)
        .overlay { shape.strokeBorder(dark ? .white.opacity(0.18) : .black.opacity(0.08), lineWidth: 0.7) }
        .shadow(color: .black.opacity(dark ? 0.5 : 0.22), radius: 22, y: 14)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { choices.close() }
    }

    /// Lit while it's pressed, or the finger is on it.
    private struct Lit: ButtonStyle {
        let on: Bool
        let color: Color

        func makeBody(configuration: Configuration) -> some View {
            configuration.label.background(on || configuration.isPressed ? color : .clear)
        }
    }
}

// MARK: - The button

/// The round button that sends. Held, it offers the other ways. With a time
/// picked for the message it's a clock.
struct SendButton: View {
    let tray: AttachmentTray?
    let canSend: Bool
    let more: SendMenu?
    let send: () -> Void
    let pickTime: () -> Void
    /// At once, after a time was picked for it.
    let sendNow: () -> Void

    /// Where it is, in the window. Nothing is drawn from it.
    private final class Place { var frame = CGRect.zero }
    @State private var place = Place()

    private var isLater: Bool { tray?.time != nil }

    private var ways: [SendChoices.Choice] {
        guard let more, canSend else { return [] }
        var ways: [SendChoices.Choice] = []
        if let also = more.alsoInChat {
            ways.append(also.wrappedValue
                ? .init("Only in the thread", "arrow.turn.down.right") { also.wrappedValue = false }
                : .init("Also send to the chat", "bubble.left") { also.wrappedValue = true })
        }
        if isLater { ways.append(.init("Send now", "arrow.up", action: sendNow)) }
        ways.append(.init("Send without a sound", "bell.slash") {
            tray?.sendsNow()
            tray?.close()
            more.silently()
        })
        if more.later != nil, !isLater { ways.append(.init("Send later…", "clock", action: pickTime)) }
        return ways
    }

    var body: some View {
        Button(action: send) {
            Image(systemName: isLater ? "clock" : "arrow.up")
                .font(.system(size: isLater ? 21 : 19, weight: isLater ? .semibold : .bold))
                .contentTransition(.symbolEffect(.replace))
                .foregroundStyle(Palette.ink)
                .frame(width: 46, height: 46)
                .background(Circle().fill(Palette.marigold))
                .opacity(canSend ? 1 : 0.45)
        }
        .buttonStyle(TapOrHold(
            hold: tray == nil || more == nil ? nil : { tray?.choices.open(ways, over: place.frame) },
            moved: { tray?.choices.point(at: $0) },
            letGo: { tray?.choices.letGo() }
        ))
        .disabled(!canSend)
        .keyboardShortcut(.return, modifiers: .command)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { place.frame = $0 }
        .accessibilityLabel(label)
        .accessibilityHint(more == nil ? "" : "Hold for more ways to send")
        .accessibilityActions {
            ForEach(ways) { way in Button(way.title, action: way.action) }
        }
    }

    private var label: String {
        guard let time = tray?.time else { return "Send" }
        return tray?.showsTime == true ? TimeFor.sending.words(time) : "Choose when to send"
    }
}

/// A tap does what the button does, a hold something else. One gesture for
/// both: with two, letting go after a hold would be a tap as well.
struct TapOrHold: PrimitiveButtonStyle {
    /// Nil where there's nothing to hold it for.
    let hold: (() -> Void)?
    /// After a hold the finger is still down: where it goes, and that it's let go.
    var moved: (CGPoint) -> Void = { _ in }
    var letGo: () -> Void = {}

    func makeBody(configuration: Configuration) -> some View {
        Held(configuration: configuration, style: self)
    }

    private struct Held: View {
        let configuration: Configuration
        let style: TapOrHold
        @Environment(\.isEnabled) private var isEnabled
        @GestureState private var touched = false
        /// It has become a hold.
        @State private var held = false
        @State private var wait: Task<Void, Never>?

        var body: some View {
            configuration.label
                .scaleEffect(touched && !held ? 0.94 : 1)
                .animation(.easeOut(duration: 0.14), value: touched && !held)
                .contentShape(Circle())
                .gesture(
                    DragGesture(minimumDistance: 0, coordinateSpace: .global)
                        .updating($touched) { _, touched, _ in touched = true }
                        .onChanged { value in
                            if held {
                                style.moved(value.location)
                            } else if wait != nil, far(value) > 12 {
                                wait?.cancel()
                            }
                        }
                        .onEnded { value in
                            if held {
                                held = false
                                style.letGo()
                            } else if far(value) < 40 {
                                configuration.trigger()
                            }
                        }
                )
                .onChange(of: touched) { _, touched in
                    wait?.cancel()
                    wait = touched && style.hold != nil ? Task { await becomesHeld() } : nil
                    // The system took the touch away: otherwise it has ended by now.
                    if !touched { held = false }
                }
                #if os(macOS)
                .background { RightClick { if isEnabled { style.hold?() } } }
                #endif
        }

        private func far(_ value: DragGesture.Value) -> CGFloat {
            hypot(value.translation.width, value.translation.height)
        }

        private func becomesHeld() async {
            guard (try? await Task.sleep(for: .milliseconds(330))) != nil, !Task.isCancelled else { return }
            held = true
            #if os(iOS)
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            #endif
            style.hold?()
        }
    }
}

#if os(macOS)
/// A right click does on the Mac what holding does. All else goes past this.
private struct RightClick: NSViewRepresentable {
    let action: () -> Void

    func makeNSView(context: Context) -> Catcher { Catcher() }
    func updateNSView(_ view: Catcher, context: Context) { view.action = action }

    static func dismantleNSView(_ view: Catcher, coordinator: ()) { view.stop() }

    final class Catcher: NSView {
        var action: () -> Void = {}
        private var watching: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stop()
            guard window != nil else { return }
            watching = NSEvent.addLocalMonitorForEvents(matching: .rightMouseDown) { [weak self] event in
                guard let self, event.window == window, bounds.contains(convert(event.locationInWindow, from: nil)) else { return event }
                action()
                return nil
            }
        }

        func stop() {
            if let watching { NSEvent.removeMonitor(watching) }
            watching = nil
        }
    }
}
#endif
