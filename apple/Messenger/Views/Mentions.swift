import SwiftUI

// Mentions: picking someone after "@", how a mention looks in a message and
// on a chat's row, what a group notifies for, and keywords. The core finds
// the mentions in a text; these screens only draw what it says.

// MARK: - While typing

/// Whom a message being written can mention.
struct Mentionable: Equatable {
    /// Usernames, without ours.
    var people: [String] = []
    /// What people go by, by username, for those who have a name.
    var names: [String: String] = [:]
    /// How many people `@everyone` notifies. Nil where it isn't offered.
    var everyone: Int?
}

/// The name being typed after "@", and whom it could be.
@MainActor
@Observable
final class MentionTyping {
    static let everyone = "everyone"

    /// Whom it could be. Empty when no name is being typed.
    private(set) var matches: [String] = []
    /// The one Return takes: the first on a Mac, elsewhere once the arrow
    /// keys of a keyboard have been used.
    private(set) var selected: Int?
    private(set) var here = Mentionable()

    @ObservationIgnored private var typed: String?
    /// Where the typing is, in characters from the start.
    @ObservationIgnored private var cursor = 0
    /// Closed with Escape, until the next "@".
    @ObservationIgnored private var closed = false

    func textChanged(from old: String, to new: String, whoIsHere: @escaping () async -> Mentionable) {
        cursor = Self.cursor(from: old, to: new)
        guard let name = mentionBeingTyped(beforeCursor: String(new.prefix(cursor))) else {
            clear()
            return
        }
        let starts = typed == nil
        typed = name
        guard starts else {
            match()
            return
        }
        Task {
            here = await whoIsHere()
            match()
        }
    }

    /// The text with `name` where it was being typed.
    func pick(_ name: String, in text: String) -> String {
        let end = text.index(text.startIndex, offsetBy: cursor, limitedBy: text.endIndex) ?? text.endIndex
        guard let at = text[..<end].lastIndex(of: "@") else { return text }
        let rest = text[end...]
        // A space to go on typing after, unless there's something there.
        let space = rest.first.map { $0.isLetter || $0.isNumber || $0 == "@" } ?? true
        clear()
        // Picked: "maya" needs no list again because "mayank" is here too.
        closed = true
        return text[..<at] + "@" + name + (space ? " " : "") + rest
    }

    /// The arrow keys. False: there's no list to move in.
    func move(_ step: Int) -> Bool {
        guard !matches.isEmpty else { return false }
        let from = selected ?? (step > 0 ? -1 : matches.count)
        selected = min(max(from + step, 0), matches.count - 1)
        return true
    }

    /// Escape. False: there's nothing to close.
    func close() -> Bool {
        guard !matches.isEmpty else { return false }
        closed = true
        match()
        return true
    }

    func clear() {
        typed = nil
        closed = false
        if !matches.isEmpty { matches = [] }
    }

    private func match() {
        var found: [String] = []
        if let typed, !closed {
            found = here.people.filter { $0.hasPrefix(typed) || isNamed($0, typed) }
            // Last, so it isn't picked by accident.
            if here.everyone != nil, Self.everyone.hasPrefix(typed) { found.append(Self.everyone) }
            // The whole name is there: nothing left to pick.
            if found == [typed] { found = [] }
        }
        matches = found
        #if os(macOS)
        selected = 0
        #else
        selected = nil
        #endif
    }

    /// Whether one of the words in someone's name starts with what's typed.
    private func isNamed(_ username: String, _ typed: String) -> Bool {
        guard !typed.isEmpty, let name = here.names[username] else { return false }
        return name.split(separator: " ").contains {
            $0.range(of: typed, options: [.anchored, .caseInsensitive, .diacriticInsensitive]) != nil
        }
    }

    /// Where typing left the cursor: behind what changed. SwiftUI says where
    /// it is only from iOS 18 and macOS 15 on.
    private static func cursor(from old: String, to new: String) -> Int {
        let before = zip(old, new).prefix { $0 == $1 }.count
        let after = zip(old.reversed(), new.reversed()).prefix { $0 == $1 }.count
        return new.count - min(after, min(old.count, new.count) - before)
    }
}

/// The people a name being typed could be: a card over the composer.
struct MentionPicker: View {
    @Environment(AppModel.self) private var model
    let typing: MentionTyping
    let pick: (String) -> Void
    @ScaledMetric(relativeTo: .body) private var rowHeight: CGFloat = 46

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(Array(typing.matches.enumerated()), id: \.element) { i, name in
                        row(name, selected: i == typing.selected)
                    }
                }
            }
            // The keyboard stays: a name is being typed on it.
            .scrollDismissesKeyboard(.never)
            .scrollBounceBehavior(.basedOnSize)
            // Four and a bit, so it shows when there are more.
            .frame(height: rowHeight * min(CGFloat(typing.matches.count), 4.4))
            .onChange(of: typing.selected) { _, i in
                if let i, typing.matches.indices.contains(i) { proxy.scrollTo(typing.matches[i]) }
            }
        }
        .background(Palette.surface, in: shape)
        .clipShape(shape)
        .overlay(shape.strokeBorder(Kit.cardLine, lineWidth: 1))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("People to mention")
    }

    private func row(_ name: String, selected: Bool) -> some View {
        let everyone = name == MentionTyping.everyone
        return Button { pick(name) } label: {
            HStack(spacing: 10) {
                if everyone {
                    Image(systemName: "person.3.fill")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.ink)
                        .frame(width: 28, height: 28)
                        .background(Palette.marigold, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                } else {
                    Avatar(title: name, size: 28, stamp: true)
                }
                Text(everyone ? name : model.bareName(name))
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                if !everyone, model.bareName(name) != name {
                    Text("@\(name)").font(.system(size: 13)).foregroundStyle(Palette.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                if everyone, let count = typing.here.everyone {
                    Text("Notifies all \(count)").font(.system(size: 13)).foregroundStyle(Palette.secondary)
                }
            }
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity, minHeight: rowHeight, maxHeight: rowHeight)
            .background(selected ? Palette.line : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

// MARK: - In a message

@MainActor
extension MessageView {
    /// The text, with its mentions bold, what's for us bolder and on marigold,
    /// and its links underlined. A mention shows the name we know the person
    /// by.
    func words(_ model: AppModel, font: Font = .body, opensLinks: Bool = true) -> Text {
        guard !runs.isEmpty else { return Text(text) }
        var whole = AttributedString()
        for run in runs {
            var piece = AttributedString(run.mention.map { "@\(model.name($0))" } ?? run.text)
            if run.forUs {
                piece.font = font.weight(.heavy)
                piece.foregroundColor = Palette.ink
                piece.backgroundColor = Palette.marigold
            } else if run.mention != nil {
                piece.font = font.weight(.semibold)
            }
            if let link = run.link {
                piece.underlineStyle = .single
                // No language: the system would hyphenate a long address, and
                // the hyphen looks like part of it.
                piece.languageIdentifier = "zxx"
                if opensLinks { piece.link = URL(string: link) }
            }
            whole.append(piece)
        }
        return Text(whole)
    }

    /// The text as it's read out: a mention is the person's name, a link the
    /// site it goes to.
    func spokenWords(_ model: AppModel) -> String {
        runs.isEmpty ? text : runs.map { run in
            if let site = run.link.flatMap({ URL(string: $0)?.host() }) { return "link to \(site)" }
            return run.mention.map { model.name($0) } ?? run.text
        }.joined()
    }
}

// MARK: - On a chat

/// The @ on a chat with something for us in it: a mention, or an answer.
struct MentionBadge: View {
    let count: Int

    var body: some View {
        Text("@")
            .font(.system(size: 14, weight: .heavy))
            .foregroundStyle(Palette.ink)
            .frame(width: 24, height: 24)
            .background(Circle().fill(Palette.marigold))
            .overlay(Circle().strokeBorder(Palette.stampLine, lineWidth: 1.5))
            .transition(.scale.combined(with: .opacity))
            .accessibilityLabel("\(count) for you")
    }
}

extension NotificationLevel {
    var title: String {
        switch self {
        case .all: "All messages"
        case .forUs: "Mentions and replies"
        }
    }
}

/// What a group notifies for, in a menu.
struct LevelMenu: View {
    @Environment(AppModel.self) private var model
    let conversation: ConversationSummary

    var body: some View {
        let id = conversation.id
        Picker(selection: Binding(get: { conversation.level }, set: { level in Task { await model.setLevel(id, level) } })) {
            ForEach([NotificationLevel.all, .forUs], id: \.self) { level in
                Text(level.title).tag(level)
            }
        } label: {
            Label("Notify me about", systemImage: "bell")
        }
        .pickerStyle(.menu)
    }
}

// MARK: - Keywords

/// Settings → Notifications → Keywords: words that count as a mention of us.
struct KeywordsView: View {
    @Environment(AppModel.self) private var model
    @State private var words: [String] = []
    @State private var typed = ""
    @State private var problem: String?

    private var new: String { typed.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        DesignPage("Keywords", back: "Notifications") {
            KitCard {
                HStack(spacing: 10) {
                    TextField("Your first name, a project…", text: $typed)
                        .font(.system(size: 16))
                        .autocorrectionDisabled()
                        .submitLabel(.done)
                        .onSubmit(add)
                    Button("Add", action: add)
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(new.isEmpty ? Palette.secondary : Palette.ink)
                        .padding(.horizontal, 14)
                        .frame(height: 34)
                        .background(new.isEmpty ? Palette.line : Palette.marigold, in: Capsule())
                        .buttonStyle(PressScale())
                        .disabled(new.isEmpty)
                }
                .padding(.leading, 14)
                .padding(.trailing, 10)
                .frame(minHeight: 54)
            }
            if let problem {
                Text(problem)
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.danger)
                    .padding(.horizontal, 6)
            }
            if !words.isEmpty {
                KitCard {
                    ForEach(Array(words.enumerated()), id: \.element) { i, word in
                        if i > 0 { KitSeparator() }
                        HStack(spacing: 10) {
                            Text(word)
                                .font(.system(size: 16))
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Button { remove(word) } label: {
                                Image(systemName: "xmark")
                                    .font(.system(size: 13, weight: .bold))
                                    .foregroundStyle(Palette.secondary)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove \(word)")
                        }
                        .padding(.leading, 14)
                        .padding(.trailing, 4)
                        .frame(minHeight: 54)
                    }
                }
                .padding(.top, 4)
            }
            KitFoot("In a group, a message with one of these words counts as a mention of you: the whole word, in capitals or not. Up to \(maxKeywords()). Only your own devices know them.")
        }
        .designFields()
        .animation(.easeOut(duration: 0.2), value: words)
        .task { words = await model.keywords() }
    }

    private func add() {
        let word = new
        guard !word.isEmpty else { return }
        Task {
            problem = await model.addKeyword(word)
            if problem == nil { typed = "" }
            words = await model.keywords()
        }
    }

    private func remove(_ word: String) {
        Task {
            problem = await model.removeKeyword(word)
            words = await model.keywords()
        }
    }
}
