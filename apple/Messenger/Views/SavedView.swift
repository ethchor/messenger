import SwiftUI

// Messages one saved for oneself, with a reminder or without. The Android app
// has the same (SavedScreen.kt).

extension MessageView {
    /// Nothing is kept in vanish mode, and there's nothing to keep of a notice.
    var canBeSaved: Bool { !system && !deleted && !vanish }

    /// "Remind me", or what there is to do about the reminder it has.
    var remindTitle: String { remindAtMs == nil ? "Remind me" : "Change reminder" }
}

/// Asks when to be reminded of a message, and sets that.
struct RemindSheet: View {
    @Environment(AppModel.self) private var model
    let message: MessageView
    let conversationId: String
    /// Once it's set, or taken away.
    var done: () -> Void = {}

    var body: some View {
        TimeSheet(use: .reminding, picked: message.remindAtMs, none: message.remindAtMs == nil ? nil : { set(nil) }) { set($0) }
    }

    private func set(_ ms: Int64?) {
        Task {
            await model.save(message.id, in: conversationId, remindAt: ms)
            done()
        }
    }
}

/// What holding a message opens over the chat: forwarding it, a time to be
/// reminded of it, and what became of it.
struct HeldSheets: ViewModifier {
    let conversationId: String
    let isGroup: Bool
    @Binding var forwarding: MessageView?
    @Binding var reminding: MessageView?
    @Binding var asking: MessageView?

    func body(content: Content) -> some View {
        content
            .sheet(item: $forwarding) { ForwardSheet(conversationId: conversationId, message: $0) }
            .sheet(item: $reminding) { RemindSheet(message: $0, conversationId: conversationId) }
            .sheet(item: $asking) { MessageInfoSheet(message: $0, conversationId: conversationId, isGroup: isGroup) }
    }
}

extension SavedMessage: Identifiable {
    public var id: String { message.id }
}

/// The messages one saved, in one chat or in all of them, those whose reminder
/// has come first. A tap opens one where it was said.
struct SavedList: View {
    @Environment(AppModel.self) private var model
    /// Nil for all chats.
    var conversationId: String?

    @State private var saved: [SavedMessage]?
    @State private var changes = 0
    @State private var now = Date.now.ms
    @State private var reminding: SavedMessage?

    private struct Reading: Equatable {
        let conversations: [ConversationSummary]
        let changes: Int
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let saved {
                ForEach(saved) { item in
                    SavedCard(
                        message: item.message,
                        chat: chat(of: item),
                        now: now,
                        open: { open(item) },
                        remind: { reminding = item },
                        done: {
                            Task {
                                await model.unsave(item.message.id)
                                changes += 1
                            }
                        }
                    )
                }
                if saved.isEmpty {
                    Text("Nothing saved. Hold a message and choose Save to find it here again.")
                        .font(.system(size: 14.5))
                        .foregroundStyle(Palette.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 30)
                        .padding(.vertical, 40)
                        .frame(maxWidth: .infinity)
                }
            }
            KitFoot(foot)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: Reading(conversations: model.conversations, changes: changes)) {
            // Again as time passes, too: a reminder may have come.
            while !Task.isCancelled {
                now = Date.now.ms
                if let list = await model.savedMessages(in: conversationId), !Task.isCancelled { saved = list }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .sheet(item: $reminding) { item in
            RemindSheet(message: item.message, conversationId: item.conversationId) { changes += 1 }
        }
    }

    private var foot: String {
        let foot = "Only you know what you saved. It's the same on all your devices."
        // Only that there may be some: which chats have any is theirs to say.
        guard conversationId == nil, model.conversations.contains(where: \.locked) else { return foot }
        return foot + " What you saved in a locked chat is in that chat's info."
    }

    private func chat(of item: SavedMessage) -> String? {
        guard conversationId == nil else { return nil }
        return model.conversations.first { $0.id == item.conversationId }.map { model.name(of: $0) }
    }

    private func open(_ item: SavedMessage) {
        let message = item.message
        model.go(to: Place(
            conversationId: item.conversationId,
            thread: message.alsoInChat ? nil : message.threadRoot,
            message: message.id,
            fromPage: true
        ))
    }
}

private struct SavedCard: View {
    @Environment(AppModel.self) private var model
    let message: MessageView
    /// Whose chat it's in, where that isn't clear.
    let chat: String?
    let now: Int64
    let open: () -> Void
    let remind: () -> Void
    let done: () -> Void

    private var hasCome: Bool { message.remindAtMs.map { $0 <= now } ?? false }

    private var who: String {
        let who = message.outgoing ? "You" : model.name(message.sender)
        guard let chat, chat != who else { return who }
        return "\(who) · \(chat)"
    }

    private var remindLabel: String {
        if message.remindAtMs == nil { return "Remind me" }
        return hasCome ? "Later" : "Change reminder"
    }

    var body: some View {
        KitCard(padding: 14) {
            VStack(alignment: .leading, spacing: 10) {
                Button(action: open) { said }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                    .accessibilityHint("Opens it in the chat")
                if let at = message.remindAtMs {
                    HStack(spacing: 6) {
                        Image(systemName: "bell").font(.system(size: 12, weight: .semibold)).accessibilityHidden(true)
                        Text("Reminder \(hasCome ? "from " : "")\(dayAndTime(at, within: true))")
                            .font(.system(size: 13.5, weight: hasCome ? .semibold : .regular))
                    }
                    .foregroundStyle(hasCome ? Palette.text : Palette.secondary)
                }
                FlowRow(spacing: 8) {
                    CardButton(hasCome ? "Done" : "Remove", filled: hasCome, action: done)
                    CardButton(remindLabel, action: remind)
                }
            }
        }
    }

    private var said: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Text(who).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                Spacer(minLength: 0)
                Text(shortTime(message.sentAtMs)).font(.system(size: 13))
            }
            .foregroundStyle(Palette.secondary)
            HStack(spacing: 10) {
                if let picture = message.attachments.first(where: \.isVisual) {
                    SmallPicture(attachment: picture, messageId: message.id, maxPixel: 160)
                        .frame(width: 52, height: 52)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                Text(message.poll.map { "Poll: \($0.question)" } ?? message.previewText)
                    .font(.system(size: 15.5))
                    .lineSpacing(2)
                    .lineLimit(6)
                    .multilineTextAlignment(.leading)
                    .foregroundStyle(Palette.text)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// A message's photo or video, to know it by. As large as it's given room for.
struct SmallPicture: View {
    let attachment: AttachmentView
    let messageId: String
    let maxPixel: CGFloat
    /// How long a video is, in the corner, where that says it's one.
    var showsLength = false

    private var thumbnail: CGImage? {
        attachment.thumbnail.flatMap { ImageCache.thumbnail($0, key: "\(messageId)/\(attachment.position)") }
    }

    var body: some View {
        Palette.text.opacity(0.08)
            .overlay {
                if let path = attachment.localPath {
                    LocalImage(path: path, isVideo: attachment.kind == .video, maxPixel: maxPixel, placeholder: thumbnail)
                } else if let thumbnail {
                    BlurredThumbnail(image: thumbnail)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                if attachment.kind == .video, showsLength {
                    Text(durationText(milliseconds: attachment.durationMs))
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(.white)
                        .shadow(color: .black.opacity(0.6), radius: 1.5, y: 1)
                        .padding(.trailing, 7)
                        .padding(.bottom, 6)
                }
            }
            .overlay {
                if attachment.kind == .video, !showsLength {
                    Image(systemName: "play.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(.white)
                        .padding(8)
                        .background(.black.opacity(0.45), in: Circle())
                }
            }
            .clipped()
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(attachment.kind == .video ? "Video" : "Photo")
    }
}
