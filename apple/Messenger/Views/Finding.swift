import SwiftUI

// Opening a chat or a thread at one of its messages: one that was found, or
// that we're reminded of. The Android app has the same (Finding.kt).

/// The message that was just come to, and where the chat stays as more of it
/// is read. An object that stays the same: only the messages it's about are
/// drawn again.
@MainActor
@Observable
final class Found {
    struct Kept: Equatable {
        let id: String
        let anchor: UnitPoint
    }

    /// The message that lights up.
    var id: String?
    /// The message that stays where it is, with more above or below it now.
    var kept: Kept?
}

/// Brings the message that's looked for into view, once it's there, and lights
/// it up. Further up in a chat, a button leads back to its end.
struct LooksBack: ViewModifier {
    @Environment(AppModel.self) private var model
    let found: Found
    let messages: [MessageView]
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
                    // Again when what's around it has its real height.
                    try? await Task.sleep(for: .milliseconds(200))
                    proxy.scrollTo(focus.messageId, anchor: .center)
                    found.id = focus.messageId
                    model.focused(focus)
                }
            }
            .onChange(of: found.kept) { _, kept in
                guard let kept else { return }
                proxy.scrollTo(kept.id, anchor: kept.anchor)
                found.kept = nil
            }
            .overlay(alignment: .bottomTrailing) {
                if !isThread, model.around != nil {
                    RoundButton(systemImage: "chevron.down", label: "Back to the latest messages") {
                        Task {
                            await model.showLatest()
                            if let last = messages.last?.id { proxy.scrollTo(last, anchor: .bottom) }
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
