import SwiftUI

// Opening a chat or a thread at one of its messages: one that was found, or
// that we're reminded of. The Android app has the same (Finding.kt).

/// The message that was just come to, and where the chat stays as more of it
/// is read. An object that stays the same: only the messages it's about are
/// drawn again.
@MainActor
@Observable
final class Found {
    /// The message that lights up.
    var id: String?
    /// The message at the top, which stays there when there's more above it.
    @ObservationIgnored var kept: String?
    /// The messages in sight, and when one last came into it.
    @ObservationIgnored private(set) var inSight: Set<String> = []
    @ObservationIgnored private var moved = Date.distantPast
    /// More from further up is on its way.
    @ObservationIgnored var looksUp = false

    func appeared(_ id: String) {
        inSight.insert(id)
        moved = .now
    }

    func disappeared(_ id: String) {
        inSight.remove(id)
    }

    /// Waits for the list to come to rest: while it still rolls, it can't be
    /// kept where it is.
    func atRest() async {
        while moved.timeIntervalSinceNow > -0.15 {
            guard (try? await Task.sleep(for: .milliseconds(50))) != nil else { return }
        }
    }
}

/// Brings the message that's looked for into view, once it's there, and lights
/// it up. Further up in a chat, a button leads back to its end.
struct LooksBack: ViewModifier {
    @Environment(AppModel.self) private var model
    let found: Found
    let messages: [MessageView]
    /// The row at the end, which isn't always a message's.
    var last: String?
    let isThread: Bool
    let proxy: ScrollViewProxy

    /// What's looked for here, once it's among the messages.
    private var wanted: Focus? {
        guard let focus = model.focus, (model.openThread != nil) == isThread,
              messages.contains(where: { $0.id == focus.messageId })
        else { return nil }
        return focus
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: wanted, initial: true) { _, focus in
                guard let focus else { return }
                proxy.scrollTo(focus.messageId, anchor: .center)
                Task {
                    // Until it's in sight: a chat that's only just opening
                    // goes nowhere yet.
                    for _ in 0..<30 where model.focus == focus && !found.inSight.contains(focus.messageId) {
                        try? await Task.sleep(for: .milliseconds(50))
                        proxy.scrollTo(focus.messageId, anchor: .center)
                    }
                    // Again when what's around it has its real height.
                    try? await Task.sleep(for: .milliseconds(100))
                    proxy.scrollTo(focus.messageId, anchor: .center)
                    found.id = focus.messageId
                    model.focused(focus)
                }
            }
            .onChange(of: messages.first?.id) {
                guard let kept = found.kept else { return }
                found.kept = nil
                proxy.scrollTo(kept, anchor: .top)
                Task {
                    // Again once those above it are there.
                    try? await Task.sleep(for: .milliseconds(30))
                    proxy.scrollTo(kept, anchor: .top)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if !isThread, model.around != nil {
                    RoundButton(systemImage: "chevron.down", label: "Back to the latest messages") {
                        Task {
                            await model.showLatest()
                            if let last { proxy.scrollTo(last, anchor: .bottom) }
                        }
                    }
                    .padding(.trailing, 14)
                    .padding(.bottom, 12)
                }
            }
    }
}

/// The light on a message that was just come to, which goes out by itself.
struct LitUp: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let id: String
    let found: Found
    @State private var light = 0.0

    func body(content: Content) -> some View {
        content
            .background {
                if light > 0 {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(Palette.marigold.opacity(0.3 * light))
                        .padding(.horizontal, -4)
                }
            }
            .onChange(of: found.id == id, initial: true) { _, on in
                guard on else { return }
                light = 1
                Task {
                    try? await Task.sleep(for: .seconds(reduceMotion ? 2 : 1))
                    if reduceMotion {
                        light = 0
                    } else {
                        withAnimation(.easeOut(duration: 0.9)) { light = 0 }
                    }
                    if found.id == id { found.id = nil }
                }
            }
    }
}
