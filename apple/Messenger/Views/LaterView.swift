import SwiftUI

// The messages that wait for their time, of all chats: a page in You. The
// Android app has the same (LaterScreen.kt).

/// The messages that wait in all chats: each can be changed, sent now or
/// dropped, and says so if it can't go by itself. In its own chat each is at
/// the end (WaitingBubble.swift).
struct LaterList: View {
    @Environment(AppModel.self) private var model
    @State private var waiting: [LaterMessage]?
    @State private var change = WaitingChange()

    /// What's read again when it changes: which one goes out changes a chat.
    private struct Reading: Equatable {
        let conversations: [ConversationSummary]
        let changes: Int
    }

    var body: some View {
        // Not a group: what follows is once for all of it, and there from the start.
        VStack(alignment: .leading, spacing: 8) {
            if let waiting {
                ForEach(waiting, id: \.id) { LaterCard(message: $0, chat: chat(of: $0), change: change) }
                if waiting.isEmpty {
                    Text("Nothing waits to go out. Hold the send button to pick a time for a message.")
                        .font(.system(size: 14.5))
                        .foregroundStyle(Palette.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 30)
                        .padding(.vertical, 40)
                        .frame(maxWidth: .infinity)
                }
            }
            if model.conversations.contains(where: { $0.locked && $0.later > 0 }) {
                KitFoot("Some wait in a locked chat too. Open the chat to see them.")
            }
            if waiting?.isEmpty == false {
                KitFoot("One of your devices has to be on at the time, and online. If none was, the message waits for your OK.")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: Reading(conversations: model.conversations, changes: change.made)) {
            // Again as time passes, too: one may be late by then.
            while !Task.isCancelled {
                if let list = await model.laterMessages(in: nil), !Task.isCancelled { waiting = list }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .modifier(ChangesWaiting(change: change))
    }

    private func chat(of message: LaterMessage) -> String? {
        model.conversations.first { $0.id == message.conversationId }.map { model.name(of: $0) }
    }
}

extension LaterMessage: Identifiable {}

private struct LaterCard: View {
    @Environment(AppModel.self) private var model
    let message: LaterMessage
    let chat: String?
    let change: WaitingChange

    var body: some View {
        KitCard(padding: 14) {
            VStack(alignment: .leading, spacing: 10) {
                if let chat {
                    Text("To \(chat)")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(1)
                }
                if let reply = message.replyTo { QuotedReply(reply: reply).foregroundStyle(Palette.text) }
                LaterWords(message: message)
                line("clock", how, Palette.secondary)
                if let problem = message.problem { line("exclamationmark.triangle", problem.words, Palette.danger) }
                FlowRow(spacing: 8) {
                    let ways = change.ways(for: message, model)
                    ForEach(ways) { way in
                        let button = CardButton(
                            way.title, filled: message.canSend && way.id == ways.first?.id,
                            color: way.danger ? Palette.danger : Palette.text, action: way.action
                        )
                        if way.danger { button.asksToDelete(message, change) } else { button }
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
    }

    private var how: String {
        var parts = [dayAndTime(message.sendAtMs)]
        if message.silent { parts.append("without a sound") }
        if message.threadRoot != nil { parts.append(message.alsoInChat ? "in a thread and the chat" : "in a thread") }
        return parts.joined(separator: " · ")
    }

    private func line(_ symbol: String, _ text: String, _ color: Color) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: symbol).font(.system(size: 12, weight: .semibold)).accessibilityHidden(true)
            Text(text).font(.system(size: 13.5))
        }
        .foregroundStyle(color)
    }
}

/// One of a few things to do with a card, under it.
struct CardButton: View {
    let label: String
    var filled = false
    var color: Color = Palette.text
    let action: () -> Void

    init(_ label: String, filled: Bool = false, color: Color = Palette.text, action: @escaping () -> Void) {
        self.label = label
        self.filled = filled
        self.color = color
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(filled ? Palette.ink : color)
                .padding(.horizontal, 14)
                .frame(minHeight: 36)
                .background(filled ? Palette.marigold : .clear, in: Capsule())
                .overlay { if !filled { Capsule().strokeBorder(Palette.line, lineWidth: 1.5) } }
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}
