import SwiftUI

// What a chat has besides words. The Android app has the same
// (SharedScreen.kt).

extension SharedKind {
    static let all: [SharedKind] = [.media, .files, .links]

    fileprivate var title: String {
        switch self {
        case .media: "Photos and videos"
        case .files: "Files"
        case .links: "Links"
        }
    }

    fileprivate var nothing: String {
        switch self {
        case .media: "No photos or videos in this chat yet."
        case .files: "No files in this chat yet."
        case .links: "No links in this chat yet."
        }
    }
}

/// A chat's photos and videos, files and links, the latest first, as far as
/// this device has them. Each opens the chat where it was sent.
struct SharedPageView: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    let back: String

    @State private var kind = SharedKind.media
    /// What there is of a kind so far. Nil until it's been looked for.
    @State private var found: Listed?

    private struct Listed {
        let kind: SharedKind
        var messages: [MessageView]
        var more: Bool
    }

    /// One picture of a message, which may have several.
    private struct Picture: Identifiable {
        let message: MessageView
        let attachment: AttachmentView
        var id: String { "\(message.id)/\(attachment.position)" }
    }

    private var messages: [MessageView] { found?.kind == kind ? found?.messages ?? [] : [] }

    private var pictures: [Picture] {
        messages.flatMap { message in
            message.attachments.filter(\.isVisual).map { Picture(message: message, attachment: $0) }
        }
    }

    var body: some View {
        ListPage(title: "Photos, files and links") {
            VStack(spacing: 6) {
                #if os(iOS)
                KitHeader(title: "Photos, files and links", back: back)
                #endif
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(SharedKind.all, id: \.self) { item in
                            FilterChip(title: item.title, selected: item == kind) { kind = item }
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 2)
                }
                .frame(height: 44)
            }
        } content: {
            switch kind {
            case .media: grid
            case .files: files
            case .links: links
            }
            if let found, found.kind == kind {
                if found.messages.isEmpty { NothingHere(text: kind.nothing) }
                if found.more, let last = found.messages.last?.id {
                    Color.clear.frame(height: 1).task(id: last) { await read(after: last) }
                }
            }
        }
        .task(id: kind) { await read(after: nil) }
    }

    private var grid: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 3), spacing: 4) {
            ForEach(pictures) { picture in
                Button { open(picture.message) } label: {
                    SmallPicture(attachment: picture.attachment, messageId: picture.message.id, maxPixel: 400)
                        .aspectRatio(1, contentMode: .fit)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(label(picture))
                .accessibilityHint("Opens it in the chat")
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 4)
    }

    private var files: some View {
        ForEach(messages) { message in
            ForEach(message.attachments.filter { $0.kind == .file }, id: \.position) { file in
                row("doc", file.fileName.isEmpty ? "File" : file.fileName, sizeText(file.size), message)
            }
        }
    }

    private var links: some View {
        ForEach(messages) { message in
            ForEach(addresses(of: message), id: \.self) { link in
                row("arrow.up.right", title(of: link, in: message), link, message)
            }
        }
    }

    /// Each once.
    private func addresses(of message: MessageView) -> [String] {
        var known = Set<String>()
        return message.blocks.flatMap(\.runs).compactMap(\.link).filter { known.insert($0).inserted }
    }

    private func title(of link: String, in message: MessageView) -> String {
        if let preview = message.preview, preview.url == link, !preview.title.isEmpty { return preview.title }
        return URL(string: link)?.host() ?? link
    }

    private func label(_ picture: Picture) -> String {
        let who = picture.message.outgoing ? "you" : model.name(picture.message.sender)
        return "\(picture.attachment.kind == .video ? "Video" : "Photo") from \(who), \(shortTime(picture.message.sentAtMs))"
    }

    private func row(_ symbol: String, _ title: String, _ detail: String, _ message: MessageView) -> some View {
        Button { open(message) } label: {
            HStack(spacing: 12) {
                Image(systemName: symbol)
                    .font(.system(size: 18))
                    .foregroundStyle(Palette.text)
                    .frame(width: 42, height: 42)
                    .background(Palette.text.opacity(0.07), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 15.5, weight: .medium))
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Text(detail).lineLimit(1)
                    Text("\(message.outgoing ? "You" : model.name(message.sender)) · \(shortTime(message.sentAtMs))").lineLimit(1)
                }
                .font(.system(size: 13))
                .foregroundStyle(Palette.secondary)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens it in the chat")
        .padding(.horizontal, 8)
    }

    private func open(_ message: MessageView) {
        model.go(to: Place(
            conversationId: conversationId,
            thread: message.alsoInChat ? nil : message.threadRoot,
            message: message.id,
            fromPage: true
        ))
    }

    private func read(after last: String?) async {
        let kind = self.kind
        let page = await model.shared(in: conversationId, kind, before: last)
        guard !Task.isCancelled, kind == self.kind else { return }
        let before = last == nil ? [] : messages
        found = Listed(kind: kind, messages: before + (page?.messages ?? []), more: page?.more == true)
    }
}
