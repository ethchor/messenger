import SwiftUI

// Finding messages. The core does it, on this device, in its encrypted
// database: the server can't. The Android app has the same (SearchScreen.kt).

/// What a search found so far.
@MainActor
@Observable
final class MessageSearch {
    /// How many come at a time.
    private static let page: UInt32 = 40

    /// What the hits are for.
    private(set) var typed = ""
    private(set) var hits: [SearchHit] = []
    /// Why there's nothing, if it's how it was asked.
    private(set) var note: String?
    /// Where the next page starts; nil if this is all.
    private(set) var next: String?

    /// Looks for `words`, in one chat or in all of them but locked ones. Call
    /// it from a task that ends once something else is typed.
    func start(_ words: String, in conversationId: String?, _ model: AppModel) async {
        guard !words.isEmpty else {
            (typed, hits, note, next) = ("", [], nil, nil)
            return
        }
        guard words != typed else { return }
        // Not at every letter. What was found stays until then.
        try? await Task.sleep(for: .milliseconds(180))
        guard !Task.isCancelled else { return }
        let page = await model.search(words, in: conversationId, after: nil, limit: Self.page)
        guard !Task.isCancelled else { return }
        (typed, hits, note, next) = (words, page?.hits ?? [], page?.note, page?.next)
    }

    func more(in conversationId: String?, _ model: AppModel) async {
        guard let after = next else { return }
        let words = typed
        let page = await model.search(words, in: conversationId, after: after, limit: Self.page)
        // Something else is looked for by now, or this came already.
        guard typed == words, next == after else { return }
        next = page?.next
        let known = Set(hits.map(\.id))
        hits += (page?.hits ?? []).filter { !known.contains($0.id) }
    }
}

extension SearchHit: Identifiable {
    public var id: String { conversationId + "/" + messageId }
}

/// A message that was found. A tap opens the chat there.
struct HitRow: View {
    @Environment(AppModel.self) private var model
    let hit: SearchHit
    /// Whose chat it's in, where that isn't clear.
    var chat: String?
    var fromPage = false

    private var place: String {
        let who = hit.outgoing ? "You" : model.name(hit.sender)
        var parts = [who]
        if let chat, chat != who { parts.append(chat) }
        if hit.threadRoot != nil { parts.append("in a thread") }
        return parts.joined(separator: " · ")
    }

    private var words: AttributedString {
        hit.text.reduce(into: AttributedString()) { whole, run in
            var part = AttributedString(run.text)
            if run.found {
                // Not by its colour alone.
                part.font = .system(size: 14.5, weight: .bold)
                part.foregroundColor = Palette.text
            }
            whole.append(part)
        }
    }

    var body: some View {
        Button {
            model.go(to: Place(conversationId: hit.conversationId, thread: hit.threadRoot, message: hit.messageId, fromPage: fromPage))
        } label: {
            HStack(alignment: .top, spacing: 12) {
                Avatar(title: hit.sender, size: 38, stamp: true)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        Text(place)
                            .font(.system(size: 14.5, weight: .semibold))
                            .foregroundStyle(Palette.text)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                        Text(shortTime(hit.sentAtMs)).font(.system(size: 13)).foregroundStyle(Palette.secondary).fixedSize()
                    }
                    Text(words)
                        .font(.system(size: 14.5))
                        .foregroundStyle(Palette.secondary)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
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
    @State private var search = MessageSearch()

    private var words: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var nothing: String {
        if words.isEmpty {
            return "Words, or parts of a search such as from:maya, has:photo, before:2026-12-01, or “several words” in quotes."
        }
        guard search.typed == words else { return "" }
        return search.note ?? "No messages with “\(words)” here."
    }

    var body: some View {
        ListPage(title: "Search this chat") {
            SearchBar(prompt: "Search this chat", query: $query) { dismiss() }
                .padding(.leading, 16)
                .padding(.trailing, 12)
                .padding(.top, 8)
        } content: {
            if search.hits.isEmpty { NothingHere(text: nothing) }
            ForEach(search.hits) { hit in
                HitRow(hit: hit, fromPage: true).padding(.horizontal, 8)
            }
            if let next = search.next {
                Color.clear.frame(height: 1).task(id: next) { await search.more(in: conversationId, model) }
            }
        }
        .task(id: words) { await search.start(words, in: conversationId, model) }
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
