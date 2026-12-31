import SwiftUI

// What became of a message, and what a call was. The Android app has the same
// (InfoSheets.kt).

/// The call a note in a chat is about.
struct NotedCall: Identifiable {
    let id: String
}

/// When a message was sent, and for one of ours, who has it and who read it.
struct MessageInfoSheet: View {
    @Environment(AppModel.self) private var model
    let message: MessageView
    let conversationId: String
    let isGroup: Bool
    @State private var info: MessageInfo?

    var body: some View {
        KitSheet(title: "Message info", close: "Done") {
            if let info {
                times(info)
                if message.outgoing {
                    if isGroup { WhoHasIt(people: info.people) }
                    if let about = aboutReceipts(info) { KitFoot(about) }
                }
            }
        }
        // Read again while it's open: word of who has it comes in meanwhile.
        .task {
            while !Task.isCancelled {
                if let now = await model.messageInfo(message.id, in: conversationId) { info = now }
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private func times(_ info: MessageInfo) -> some View {
        KitCard {
            KitValue("Sent", value: waits ? "Not yet" : dayAndTime(info.sentAtMs))
            if let at = info.receivedAtMs { InfoRow("Received", dayAndTime(at)) }
            // In a chat with one person their name needs no saying.
            if message.outgoing, !isGroup, let them = info.people.first {
                InfoRow("Delivered", (them.deliveredAtMs ?? them.readAtMs).map { dayAndTime($0) } ?? "No word yet")
                InfoRow("Read", them.readAtMs.map { dayAndTime($0) } ?? "No word yet")
            }
            if let at = info.editedAtMs { InfoRow("Edited", dayAndTime(at)) }
            if let at = message.disappearsAtMs { InfoRow("Disappears", dayAndTime(at)) }
            if size > 0 {
                InfoRow(
                    message.attachments.count == 1 ? "File size" : "Size of files",
                    ByteCountFormatter.string(fromByteCount: size, countStyle: .file)
                )
            }
        }
    }

    private var waits: Bool { message.status == .sending || message.status == .failed }

    private var size: Int64 { message.attachments.reduce(0) { $0 + Int64(clamping: $1.size) } }

    private func aboutReceipts(_ info: MessageInfo) -> String? {
        if !info.receiptsOn {
            return "Your read receipts are off, so you don't see who has your messages or read them. Turn them on under You, Privacy. It goes both ways."
        }
        if info.people.isEmpty { return "Who has a message is noted once it's sent. For older ones it wasn't." }
        if !info.people.contains(where: { $0.deliveredAtMs == nil && $0.readAtMs == nil }) { return nil }
        return "There's no word from people whose read receipts are off, or whose app is older. They may have it all the same."
    }
}

/// In a group: who read it, who has it, and who hasn't said.
private struct WhoHasIt: View {
    let people: [MessagePerson]

    var body: some View {
        let unread = people.filter { $0.readAtMs == nil }
        section("Read by", people.filter { $0.readAtMs != nil }) { $0.readAtMs }
        section("Delivered to", unread.filter { $0.deliveredAtMs != nil }) { $0.deliveredAtMs }
        section("No word yet", unread.filter { $0.deliveredAtMs == nil }) { _ in nil }
    }

    @ViewBuilder
    private func section(_ label: String, _ people: [MessagePerson], at: @escaping (MessagePerson) -> Int64?) -> some View {
        if !people.isEmpty {
            KitLabel(label, trailing: "\(people.count)")
            KitCard {
                ForEach(people, id: \.username) { person in
                    if person.username != people.first?.username { KitSeparator() }
                    PersonRow(username: person.username, atMs: at(person))
                }
            }
        }
    }
}

/// Who called, when, for how long, and in a group who joined.
struct CallInfoSheet: View {
    @Environment(AppModel.self) private var model
    let callId: String
    @State private var info: CallInfo?

    var body: some View {
        KitSheet(title: info?.video == true ? "Video call info" : "Call info", close: "Done") {
            if let info {
                facts(info)
                if !info.people.isEmpty {
                    KitLabel("Who joined", trailing: "\(info.people.count)")
                    KitCard {
                        ForEach(info.people, id: \.username) { guest in
                            if guest.username != info.people.first?.username { KitSeparator() }
                            PersonRow(username: guest.username, atMs: guest.joinedAtMs)
                        }
                    }
                }
            }
        }
        .task {
            while !Task.isCancelled {
                if let now = await model.callInfo(callId) { info = now }
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private func facts(_ info: CallInfo) -> some View {
        KitCard {
            KitValue(info.isGroup ? "Started by" : "Called by", value: info.outgoing ? "You" : model.name(info.startedBy))
            InfoRow("Started", dayAndTime(info.startedAtMs))
            if let at = info.answeredAtMs { InfoRow(info.isGroup ? "You joined" : "Answered", dayAndTime(at)) }
            if let at = info.endedAtMs { InfoRow("Ended", dayAndTime(at)) }
            if let lasted = info.lasted { InfoRow("Lasted", lasted) }
            if let outcome = info.outcome { InfoRow("What happened", outcome) }
        }
    }
}

private extension CallInfo {
    /// "12 min 4 s". A group's call lasts from its start, one with a person
    /// from the answer.
    var lasted: String? {
        guard let from = isGroup ? startedAtMs : answeredAtMs, let endedAtMs else { return nil }
        let seconds = max(0, endedAtMs - from) / 1000
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60)
        if h > 0 { return "\(h) h \(m) min" }
        return m > 0 ? "\(m) min \(s) s" : "\(s) s"
    }

    /// Why there was no call, or why it broke off. Nil if there's nothing to add.
    var outcome: String? {
        if endedAtMs == nil { return "It's still going" }
        if endReason == .failed { return "It broke off" }
        if isGroup || answeredAtMs != nil { return nil }
        switch endReason {
        case .declined: return outgoing ? "They declined" : "You declined"
        case .busy: return "They were on another call"
        default: return outgoing ? "No answer" : "You missed it"
        }
    }
}

/// A row under another one.
private struct InfoRow: View {
    let label: String
    let value: String

    init(_ label: String, _ value: String) {
        (self.label, self.value) = (label, value)
    }

    var body: some View {
        KitSeparator()
        KitValue(label, value: value)
    }
}

private struct PersonRow: View {
    @Environment(AppModel.self) private var model
    let username: String
    let atMs: Int64?

    var body: some View {
        HStack(spacing: 12) {
            Avatar(title: username, size: 34)
            Text(username == model.account?.username ? "You" : model.name(username))
                .font(.system(size: 16))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let atMs {
                Text(dayAndTime(atMs)).font(.system(size: 14.5)).foregroundStyle(Palette.secondary)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frame(minHeight: 54)
        .accessibilityElement(children: .combine)
    }
}

/// A note in the chat ("You turned on vanish mode"): a dashed pill. One with
/// more to say is a card, which a pill's round ends leave no room for.
struct ChatNote: View {
    let text: String
    /// What it leads to, for a note about a call.
    var open: (() -> Void)?

    /// More than fits on a line or two.
    private var long: Bool { text.count > 60 }

    var body: some View {
        Group {
            if let open {
                Button(action: open) { words }
                    .buttonStyle(.plain)
                    .accessibilityHint("Shows call info")
            } else {
                words
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
    }

    @ViewBuilder private var words: some View {
        if long {
            let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
            HStack(alignment: .firstTextBaseline, spacing: 9) {
                Image(systemName: "info.circle").font(.system(size: 14, weight: .medium))
                Text(text)
                    .font(.footnote)
                    .lineSpacing(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            // Solid, so the chat's paper doesn't show through the words.
            .background(Palette.chatSheet, in: shape)
            .overlay(shape.strokeBorder(Color.secondary.opacity(0.25), lineWidth: 1))
            .frame(maxWidth: 330)
        } else {
            let shape = RoundedRectangle(cornerRadius: 13, style: .continuous)
            HStack(spacing: 5) {
                Text(text).multilineTextAlignment(.center)
                if open != nil { Image(systemName: "info.circle").imageScale(.small) }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .background(Palette.chatSheet, in: shape)
            .overlay(shape.strokeBorder(Color.secondary.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [3, 3])))
            .contentShape(shape)
        }
    }
}
