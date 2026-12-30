import SwiftUI

// The messages that wait for their time. The Android app has the same
// (LaterScreen.kt).

/// The messages that wait, in one chat or in all of them: each can be changed,
/// sent now or dropped, and says so if it can't go by itself.
struct LaterList: View {
    @Environment(AppModel.self) private var model
    /// Nil for all chats.
    var conversationId: String?

    @State private var waiting: [LaterMessage]?
    @State private var changes = 0
    @State private var rewriting: LaterMessage?
    @State private var retiming: LaterMessage?
    @State private var dropping: LaterMessage?

    /// What's read again when it changes: which one goes out changes a chat.
    private struct Reading: Equatable {
        let conversations: [ConversationSummary]
        let changes: Int
    }

    var body: some View {
        // Not a group: what follows is once for all of it, and there from the start.
        VStack(alignment: .leading, spacing: 8) {
            if let waiting {
                ForEach(waiting, id: \.id) { message in
                    LaterCard(
                        message: message,
                        chat: chat(of: message),
                        send: { change { await model.sendLaterNow(message) } },
                        time: { retiming = message },
                        words: message.poll == nil ? { rewriting = message } : nil,
                        drop: { dropping = message }
                    )
                }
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
            if conversationId == nil, model.conversations.contains(where: { $0.locked && $0.later > 0 }) {
                KitFoot("Some wait in a locked chat too. Open the chat to see them.")
            }
            if waiting?.isEmpty == false {
                KitFoot("One of your devices has to be on at the time, and online. If none was, the message waits for your OK.")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: Reading(conversations: model.conversations, changes: changes)) {
            // Again as time passes, too: one may be late by then.
            while !Task.isCancelled {
                if let list = await model.laterMessages(in: conversationId), !Task.isCancelled { waiting = list }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .sheet(item: $rewriting) { message in
            EditMessageSheet(text: message.text) { text in
                change { await model.changeLater(message, text: text) }
            }
        }
        .sheet(item: $retiming) { message in
            WhenSheet(title: "Send later", use: .sending, picked: message.sendAtMs) { ms in
                change { await model.changeLater(message, at: ms) }
            }
        }
        .confirmationDialog(
            "Delete this message?",
            isPresented: Binding(get: { dropping != nil }, set: { if !$0 { dropping = nil } }),
            titleVisibility: .visible,
            presenting: dropping
        ) { message in
            Button("Delete", role: .destructive) { change { await model.cancelLater(message) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("It won't be sent. It goes from your other devices too.")
        }
    }

    /// Whose chat it's for, where that isn't clear.
    private func chat(of message: LaterMessage) -> String? {
        guard conversationId == nil else { return nil }
        return model.conversations.first { $0.id == message.conversationId }.map { model.name(of: $0) }
    }

    private func change(_ work: @escaping @MainActor () async -> Void) {
        Task {
            await work()
            changes += 1
        }
    }
}

extension LaterMessage: Identifiable {}

private struct LaterCard: View {
    @Environment(AppModel.self) private var model
    let message: LaterMessage
    let chat: String?
    let send: () -> Void
    let time: () -> Void
    /// Nil for a poll, which can't be edited.
    let words: (() -> Void)?
    let drop: () -> Void

    var body: some View {
        KitCard(padding: 14) {
            VStack(alignment: .leading, spacing: 10) {
                if let chat {
                    Text("To \(chat)")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(1)
                }
                if let reply = message.replyTo {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(model.name(reply.sender)).font(.caption.bold())
                        Text(reply.text).font(.caption).lineLimit(2)
                    }
                    .foregroundStyle(Palette.text)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Palette.text.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                said
                line("clock", how, Palette.secondary)
                if let problem = message.problem { line("exclamationmark.triangle", problem.words, Palette.danger) }
                FlowRow(spacing: 8) {
                    if message.canSend {
                        CardButton(message.problem == .newSafetyNumber ? "Send anyway" : "Send now", filled: true, action: send)
                    }
                    CardButton("Change time", action: time)
                    if let words { CardButton("Edit", action: words) }
                    CardButton("Delete", color: Palette.danger, action: drop)
                }
            }
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var said: some View {
        if let poll = message.poll {
            VStack(alignment: .leading, spacing: 4) {
                Text("Poll").font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Palette.secondary)
                MessageParts(text: poll.question, blocks: poll.questionBlocks, color: Palette.text, font: .body)
                ForEach(Array(poll.options.enumerated()), id: \.offset) { _, option in
                    Text("• \(option.text)").font(.system(size: 14.5)).foregroundStyle(Palette.secondary)
                }
            }
            .foregroundStyle(Palette.text)
        } else {
            // Links do nothing here: it isn't sent yet.
            MessageParts(text: message.text, blocks: message.blocks, color: Palette.text, font: .body)
                .foregroundStyle(Palette.text)
                .tint(Palette.text)
                .allowsHitTesting(false)
        }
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

extension LaterProblem {
    /// Why it doesn't go by itself, and what to do about it.
    fileprivate var words: String {
        switch self {
        case .late: "It didn't go out: none of your devices was on and online at its time. Send it now, or pick another time."
        case .newSafetyNumber: "Their safety number has changed since you wrote this. Compare it first if this is sensitive."
        case .blocked: "You blocked them. Unblock them to send it."
        case .onlyAdmins: "Only admins can send messages in this group now."
        case .fellBehind: "This device fell behind in the chat, so it can't send here."
        case .ended: "The chat has ended, or you're not in it any more."
        }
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

/// Over the box in a chat with messages that wait.
struct WaitingBar: View {
    let count: Int
    /// One of them can't go by itself.
    let stuck: Bool
    let open: () -> Void

    private var words: String {
        if stuck { return "A message didn't go out" }
        return count == 1 ? "1 message to send later" : "\(count) messages to send later"
    }

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                Image(systemName: stuck ? "exclamationmark.triangle" : "clock")
                    .foregroundStyle(stuck ? Palette.danger : Palette.marigold)
                Text(words).font(.system(size: 14, weight: .semibold)).foregroundStyle(Palette.text)
                Spacer(minLength: 8)
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 48)
            .background(Color.incomingBubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .padding(.horizontal, 10)
        .padding(.top, 6)
    }
}
