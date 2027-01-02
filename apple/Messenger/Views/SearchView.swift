import SwiftUI

// Finding messages. The core does it, on this device, in its encrypted
// database: the server can't. The Android app has the same (SearchScreen.kt).

/// What's looked for: words, everything with photos, links, files or polls in
/// it, or one among the other.
struct SearchWish: Hashable {
    var words = ""
    var only: SearchKind?

    var isEmpty: Bool { words.isEmpty && only == nil }

    /// Where there's nothing like it: "No photos with “goa”."
    func nothing(else things: String = "messages", here: Bool = false) -> String {
        let place = here ? " here" : ""
        let what = only?.title.lowercased() ?? things
        return words.isEmpty ? "No \(what)\(place) yet." : "No \(what) with “\(words)”\(place)."
    }
}

extension SearchKind {
    static let all: [SearchKind] = [.photos, .links, .files, .polls]

    var title: String {
        switch self {
        case .photos: "Photos"
        case .links: "Links"
        case .files: "Files"
        case .polls: "Polls"
        }
    }

    /// Its sign, in the colour of what's around it.
    var sign: Image {
        switch self {
        case .photos: Image(systemName: "photo")
        case .links: Image(systemName: "link")
        case .files: Image(systemName: "doc")
        case .polls: Self.bars
        }
    }

    /// Three bars, as tall as a letter, with the room around them that a symbol has.
    private static let bars = Image(size: CGSize(width: 14.6, height: 13)) { context in
        for (x, height) in [(1.5, 8.2), (6.2, 13.0), (10.9, 6.2)] {
            context.fill(Path(roundedRect: CGRect(x: x, y: 13 - height, width: 2.2, height: height), cornerRadius: 1.1), with: .color(.black))
        }
    }.renderingMode(.template)
}

/// What a search found so far.
@MainActor
@Observable
final class MessageSearch {
    /// How many come at a time.
    private static let page: UInt32 = 40

    /// What the hits are for.
    private(set) var wish = SearchWish()
    private(set) var hits: [SearchHit] = []
    /// Why there's nothing, if it's how it was asked.
    private(set) var note: String?
    /// Where the next page starts; nil if this is all.
    private(set) var next: String?

    /// Looks in one chat or in all of them but locked ones. Call it from a
    /// task that ends once something else is asked for.
    func start(_ wish: SearchWish, in conversationId: String?, _ model: AppModel) async {
        guard !wish.isEmpty else {
            (self.wish, hits, note, next) = (wish, [], nil, nil)
            return
        }
        guard wish != self.wish else { return }
        // Not at every letter. What was found stays until then.
        if wish.words != self.wish.words { try? await Task.sleep(for: .milliseconds(180)) }
        guard !Task.isCancelled else { return }
        let page = await model.search(wish, in: conversationId, after: nil, limit: Self.page)
        guard !Task.isCancelled else { return }
        (self.wish, hits, note, next) = (wish, page?.hits ?? [], page?.note, page?.next)
    }

    func more(in conversationId: String?, _ model: AppModel) async {
        guard let after = next else { return }
        let wish = wish
        let page = await model.search(wish, in: conversationId, after: after, limit: Self.page)
        // Something else is looked for by now, or this came already.
        guard self.wish == wish, next == after else { return }
        next = page?.next
        let known = Set(hits.map(\.id))
        hits += (page?.hits ?? []).filter { !known.contains($0.id) }
    }
}

extension SearchHit: Identifiable {
    public var id: String { conversationId + "/" + messageId }
}

/// Under the search field: only what has photos, links, files or polls. A
/// second tap lets go of it.
struct SearchChips: View {
    @Binding var only: SearchKind?
    /// In a sidebar they're a size down, like the filters they take the place of.
    @Environment(\.wideLayout) private var wide

    var body: some View {
        // It scrolls only if they don't fit.
        ViewThatFits(in: .horizontal) {
            chips
            ScrollView(.horizontal, showsIndicators: false) { chips }
        }
    }

    private var chips: some View {
        HStack(spacing: wide ? 5 : 8) {
            ForEach(SearchKind.all, id: \.self) { kind in
                let chosen = only == kind
                Button { only = chosen ? nil : kind } label: {
                    HStack(spacing: wide ? 4 : 7) {
                        kind.sign.font(.system(size: wide ? 11 : 13.5, weight: .medium)).frame(width: wide ? 15 : 18)
                        Text(kind.title).font(.system(size: wide ? 13 : 14.5, weight: .medium)).fixedSize()
                    }
                    .foregroundStyle(chosen ? Palette.home : Palette.text)
                    .padding(.leading, wide ? 7 : 11)
                    .padding(.trailing, wide ? 9 : 13)
                    .frame(height: wide ? 32 : 36)
                    .background(Capsule().fill(chosen ? Palette.text : Palette.surface))
                    .overlay(Capsule().strokeBorder(chosen ? Palette.text : Palette.line, lineWidth: 1))
                    .contentShape(Capsule())
                }
                .buttonStyle(PressScale())
                .accessibilityLabel("Only \(kind.title.lowercased())")
                .accessibilityAddTraits(chosen ? .isSelected : [])
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 8)
        .animation(.easeOut(duration: 0.2), value: only)
    }
}

/// Over the chats, and over the messages, that were found.
struct FoundHeading: View {
    let text: String
    /// The header over the first one keeps room itself.
    var isFirst = false
    var below: CGFloat = 0

    var body: some View {
        Text(text)
            .font(.system(size: 13, weight: .semibold))
            .foregroundStyle(Palette.secondary)
            .frame(maxWidth: .infinity, minHeight: 20, alignment: .leading)
            .padding(.horizontal, 20)
            .padding(.top, isFirst ? 4 : 20)
            .padding(.bottom, below)
            .accessibilityAddTraits(.isHeader)
    }
}

/// What was found in a line: a little heavier, and marigold.
private func found(_ text: some StringProtocol, size: CGFloat) -> Text {
    #if os(iOS)
    let font = Font(UIFont.systemFont(ofSize: size, weight: UIFont.Weight(0.35)))
    #else
    let font = Font(NSFont.systemFont(ofSize: size, weight: NSFont.Weight(0.35)))
    #endif
    return Text(text).font(font).foregroundColor(Palette.waits)
}

/// A name or a chat's title, and when it was. Both grow with the text size.
private struct FoundTitle: View {
    @Environment(AppModel.self) private var model
    let title: Text
    let ms: Int64
    let scale: CGFloat

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            title
                .font(.system(size: 16 * scale, weight: .semibold))
                .foregroundStyle(Palette.text)
                .lineLimit(1)
            Spacer(minLength: 0)
            Text(listTime(ms, today: model.today))
                .font(.system(size: 13 * scale))
                .foregroundStyle(Palette.secondary)
                .fixedSize()
        }
        .frame(minHeight: 20 * scale)
    }
}

/// A chat that was found by its name.
struct FoundChatRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.wideLayout) private var wide
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 1
    let chat: ConversationSummary
    let words: String

    private var title: Text {
        let name = model.name(of: chat)
        let words = words.hasPrefix("@") ? String(words.dropFirst()) : words
        guard !words.isEmpty, let part = name.localizedStandardRange(of: words) else { return Text(name) }
        return Text(name[..<part.lowerBound]) + found(name[part], size: 16 * scale) + Text(name[part.upperBound...])
    }

    private var scale: CGFloat { wide ? size * 0.9 : size }

    var body: some View {
        HStack(spacing: 14) {
            Avatar(chat: chat, size: wide ? min(44 * size, 64) : min(54 * size, 72), stamp: true)
            VStack(alignment: .leading, spacing: 2) {
                FoundTitle(title: title, ms: chat.lastActivityMs, scale: scale)
                Text(model.lastWords(of: chat))
                    .lines(15 * scale, 20 * scale)
                    .foregroundStyle(Palette.secondary)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 9)
        // All of it can be held.
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// A message that was found: the chat it's in, and what it says. A tap opens
/// the chat there.
struct HitRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.wideLayout) private var wide
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 1
    let hit: SearchHit
    /// The chat it's in. In that chat's own search there's none, and it says
    /// who wrote it instead.
    var chat: ConversationSummary?
    var fromPage = false

    private var scale: CGFloat { wide ? size * 0.9 : size }
    private var who: String { hit.outgoing ? "You" : model.name(hit.sender) }

    /// Before its words, as in the chat list: who wrote them, where that isn't
    /// clear, and whether it's in a thread.
    private var lead: String {
        let inThread = hit.threadRoot != nil
        guard let chat, hit.outgoing || chat.kind == .group else { return inThread ? "In a thread: " : "" }
        return inThread ? "\(who) in a thread: " : "\(who): "
    }

    private var words: Text {
        var line = Text(lead)
        if let sign { line = line + Text(sign).font(.system(size: 13 * scale)) + Text("\u{2002}").font(.system(size: 12 * scale)) }
        return hit.text.reduce(line) { $0 + ($1.found ? found($1.text, size: 15 * scale) : Text($1.text)) }
    }

    private var sign: Image? {
        switch hit.kind {
        case .file: SearchKind.files.sign
        case .poll: SearchKind.polls.sign
        case .message: nil
        }
    }

    var body: some View {
        Button {
            model.go(to: Place(conversationId: hit.conversationId, thread: hit.threadRoot, message: hit.messageId, fromPage: fromPage))
        } label: {
            VStack(alignment: .leading, spacing: 0) {
                FoundTitle(title: Text(chat.map { model.name(of: $0) } ?? who), ms: hit.sentAtMs, scale: scale)
                HStack(spacing: 12) {
                    words
                        .lines(15 * scale, 20 * scale)
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                        .padding(.top, 2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let picture = hit.picture {
                        SmallPicture(attachment: picture, messageId: hit.messageId, maxPixel: 150)
                            .frame(width: 44, height: 44)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 11)
            .overlay(alignment: .bottom) { Palette.line.frame(height: 0.7).padding(.leading, 20) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens it in the chat")
    }
}

/// Searches one chat, which may be a locked one: it's open.
struct ChatSearchPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let conversationId: String
    @State private var query = ""
    @State private var only: SearchKind?
    @State private var search = MessageSearch()

    private var wish: SearchWish { SearchWish(words: query.trimmingCharacters(in: .whitespacesAndNewlines), only: only) }

    private var nothing: String {
        if wish.isEmpty {
            return "Words, or parts of a search such as from:maya, has:photo, before:2026-12-01, or “several words” in quotes."
        }
        guard search.wish == wish else { return "" }
        return search.note ?? wish.nothing(here: true)
    }

    var body: some View {
        ScrollViewReader { proxy in
            ListPage(title: "Search this chat") {
                VStack(alignment: .leading, spacing: 12) {
                    SearchBar(prompt: "Search this chat", query: $query) { dismiss() }
                        .padding(.horizontal, 16)
                    SearchChips(only: $only)
                }
                .padding(.top, 8)
            } content: {
                Color.clear.frame(height: 0).id("top")
                if search.hits.isEmpty { NothingHere(text: nothing) }
                ForEach(search.hits) { HitRow(hit: $0, fromPage: true) }
                if let next = search.next {
                    Color.clear.frame(height: 1).task(id: next) { await search.more(in: conversationId, model) }
                }
            }
            // What's new starts at its top.
            .onChange(of: search.wish) { proxy.scrollTo("top", anchor: .top) }
        }
        .task(id: wish) { await search.start(wish, in: conversationId, model) }
    }
}

/// In the middle of a page with nothing on it.
struct NothingHere: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 14.5))
            .lineSpacing(3)
            .foregroundStyle(Palette.secondary)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 30)
            .padding(.vertical, 40)
            .frame(maxWidth: .infinity)
    }
}
