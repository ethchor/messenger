import SwiftUI

// What's being written stays in its box: in a chat, and in each thread. The
// Android app has the same (Drafts.kt).

/// Keeps what's in the box of a chat, or of a thread in it. An object that
/// stays the same: the box is written in all the time, and nothing is drawn
/// from this.
@MainActor
final class DraftKeeper {
    struct Words: Equatable {
        var text = ""
        var replyTo: String?
    }

    /// What's in the box now.
    fileprivate(set) var now = Words()
    /// What the core has.
    private var kept = Words()
    /// What was left here has been looked up. Until then an empty box says
    /// nothing about it.
    private var isRead = false
    /// The text it came back with, which nobody is typing.
    private var left: String?

    fileprivate func read(_ model: AppModel, _ conversationId: String, _ thread: String?) async -> Draft? {
        guard !isRead else { return nil }
        let draft = await model.draft(in: conversationId, thread: thread)
        isRead = true
        guard let draft else { return nil }
        kept = Words(text: draft.text, replyTo: draft.replyTo?.id)
        // Not over what was typed in the meantime.
        guard now == Words() else { return nil }
        left = draft.text
        return draft
    }

    fileprivate func keep(_ model: AppModel, _ conversationId: String, _ thread: String?) {
        guard now != kept, isRead || !now.text.isEmpty else { return }
        kept = now
        model.keepDraft(now.text, replyTo: now.replyTo, in: conversationId, thread: thread)
    }

    /// Whether `text` is there because someone typed it.
    func isTyped(_ text: String) -> Bool {
        defer { left = nil }
        return text != left
    }
}

/// Puts back what was left in a box, and keeps what's written in it.
struct KeepsDraft: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.scenePhase) private var phase
    let keeper: DraftKeeper
    let conversationId: String
    var thread: String?
    @Binding var text: String
    @Binding var replyTo: ReplyPreview?

    func body(content: Content) -> some View {
        let words = DraftKeeper.Words(text: text, replyTo: replyTo?.id)
        content
            .task {
                guard let draft = await keeper.read(model, conversationId, thread) else { return }
                text = draft.text
                replyTo = draft.replyTo
            }
            .onChange(of: words) { _, words in keeper.now = words }
            .task(id: words) {
                // At a pause in the typing. Once it's sent, at once.
                if !words.text.isEmpty {
                    try? await Task.sleep(for: .milliseconds(500))
                    guard !Task.isCancelled else { return }
                }
                keep()
            }
            // The system may stop an app that isn't on screen.
            .onChange(of: phase) { _, phase in
                if phase != .active { keep() }
            }
            .onDisappear { keep() }
    }

    private func keep() { keeper.keep(model, conversationId, thread) }
}

extension MessageView {
    /// The message as what another answers.
    var asAnswered: ReplyPreview { ReplyPreview(id: id, sender: sender, text: previewText) }
}

extension ConversationSummary {
    /// The draft to show in the list. What's new in the chat comes first.
    var draftInList: String? {
        guard active, !locked, unread == 0, let draft else { return nil }
        let words = draft.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return words.isEmpty ? nil : words
    }
}
