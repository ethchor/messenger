import SwiftUI

// Polls: the card in a message's bubble, who chose what, and the form that
// makes one. The Android app has the same (Polls.kt).

/// A poll in its bubble: what it asks, and each answer filling up with the
/// share of people who chose it. A tap on an answer votes for it, and
/// another takes that back.
struct PollCard<Foot: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let poll: PollView
    let message: MessageView
    let conversationId: String
    let colors: PollColors
    /// Only the first so many answers, where there's no room for all.
    var most = 10
    /// The message's time, beside how many voted.
    @ViewBuilder let foot: Foot
    /// What we chose just now, until the chat has it. Someone else's vote
    /// coming in meanwhile doesn't undo it.
    @State private var chosen: [Int]?
    /// Goes up with each vote, to be felt.
    @State private var votes = 0
    @State private var showsVotes = false

    /// With our choice of just now in it.
    private var shown: PollView {
        guard let chosen, let me = model.account?.username else { return poll }
        return poll.choosing(chosen, me: me)
    }

    var body: some View {
        let shown = shown
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 1) {
                MessageWords(poll.question, poll.questionBlocks, color: colors.words, font: .system(size: 17, weight: .semibold))
                    .fixedSize(horizontal: false, vertical: true)
                if poll.closed || poll.multiple {
                    Text(poll.closed ? "This poll is closed" : "Choose one or more")
                        .font(.system(size: 13))
                        .opacity(0.7)
                }
            }
            .padding(.horizontal, 4)
            .padding(.bottom, 3)
            ForEach(Array(shown.options.prefix(most).enumerated()), id: \.offset) { place, option in
                answer(option, at: place, of: shown)
            }
            HStack(spacing: 12) {
                if shown.options.count > most {
                    Text("And \(shown.options.count - most) more").font(.caption2).opacity(0.7)
                } else {
                    howMany(shown)
                }
                Spacer(minLength: 0)
                foot
            }
            .padding(.horizontal, 4)
            .padding(.top, 1)
        }
        .frame(maxWidth: 294, alignment: .leading)
        // Nearer to the bubble's edge than words are.
        .padding(.leading, -2)
        .padding(.top, 4)
        .padding(.bottom, 2)
        .animation(reduceMotion ? nil : .spring(response: 0.42, dampingFraction: 0.8), value: shown)
        .sensoryFeedback(.selection, trigger: votes)
        .sheet(isPresented: $showsVotes) { PollVotes(poll: poll) }
    }

    private func answer(_ option: PollOption, at place: Int, of poll: PollView) -> some View {
        let count = option.voters.count
        return PollAnswer(
            option: option,
            share: Double(count) / Double(max(1, poll.voters)),
            faces: Array(option.voters.filter { $0 != model.account?.username }.prefix(3)),
            colors: colors
        )
        .contentShape(RoundedRectangle(cornerRadius: 23, style: .continuous))
        // Not a button: that would keep a long press on it from opening the
        // message's menu.
        .onTapGesture { vote(place) }
        #if os(macOS)
        .focusable(!poll.closed)
        .onKeyPress(.space) { vote(place); return .handled }
        #endif
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(option.text)
        .accessibilityValue(count == 1 ? "1 vote" : "\(count) votes")
        .accessibilityAddTraits(poll.closed ? [] : .isButton)
        .accessibilityAddTraits(option.mine ? .isSelected : [])
        .accessibilityAction { vote(place) }
    }

    /// How many voted. A tap shows who chose what.
    @ViewBuilder
    private func howMany(_ poll: PollView) -> some View {
        if poll.voters == 0 {
            Text("No votes yet").font(.caption2).opacity(0.7)
        } else {
            Button { showsVotes = true } label: {
                Text(poll.multiple ? "\(poll.voters) voted" : poll.voters == 1 ? "1 vote" : "\(poll.voters) votes")
                    .font(.caption2)
                    .opacity(0.7)
                    // Easier to hit than it looks.
                    .padding(.vertical, 10)
                    .padding(.trailing, 30)
                    .contentShape(Rectangle())
                    .padding(.vertical, -10)
            }
            .buttonStyle(.plain)
            .accessibilityHint("Shows who chose what")
        }
    }

    private func vote(_ place: Int) {
        guard !poll.closed else { return }
        let before = shown.options.indices.filter { shown.options[$0].mine }
        let choices = before.contains(place) ? before.filter { $0 != place } : (poll.multiple ? before : []) + [place]
        chosen = choices
        votes += 1
        Task {
            await model.vote(choices, on: message, in: conversationId)
            if chosen == choices { chosen = nil }
        }
    }
}

/// What a poll is drawn in, on its bubble.
struct PollColors {
    /// The bubble, and the words on it.
    let ground: Color
    let words: Color
    /// Our own choice, and the words on that.
    let ours: Color
    let onOurs: Color

    /// Marigold on others' bubbles. Ours may be marigold itself, so there the
    /// two change places.
    init(message: MessageView, ink: Ink) {
        ground = message.outgoing ? ink.bubble : .incomingBubble
        words = message.outgoing ? ink.onBubble : Palette.text
        ours = message.outgoing ? words : Palette.marigold
        onOurs = message.outgoing ? ground : Palette.ink
    }
}

/// One answer: a pill that fills from the left.
private struct PollAnswer: View {
    let option: PollOption
    /// How much of it is full, of 1.
    let share: Double
    let faces: [String]
    let colors: PollColors

    /// As high as wide, for a full end on either side.
    private static let least: CGFloat = 46
    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Self.least / 2, style: .continuous) }

    var body: some View {
        row(words: colors.words, ground: colors.ground)
            .background { filled { colors.words.opacity(option.mine ? 0 : 0.2) } }
            .background(colors.words.opacity(0.09), in: shape)
            // Our own choice: the same once more in its colours, as far as it
            // is full. So the words change colour where it ends.
            .overlay {
                filled {
                    row(words: colors.onOurs, ground: colors.ours).background(colors.ours)
                }
                .opacity(option.mine ? 1 : 0)
            }
    }

    private func filled(@ViewBuilder _ content: () -> some View) -> some View {
        content().mask {
            GeometryReader { space in
                shape.frame(width: share > 0 ? max(Self.least, space.size.width * share) : 0)
            }
        }
    }

    private func row(words: Color, ground: Color) -> some View {
        HStack(spacing: 9) {
            if option.mine {
                Image(systemName: "checkmark")
                    .font(.system(size: 10.5, weight: .bold))
                    .foregroundStyle(ground)
                    .frame(width: 21, height: 21)
                    .background(words, in: Circle())
                    .transition(.scale(scale: 0.4).combined(with: .opacity))
            }
            Text(option.text)
                .font(.system(size: 16, weight: .medium))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: -11) {
                ForEach(faces, id: \.self) { name in
                    Avatar(title: name, size: 26)
                        .padding(2)
                        .background(ground, in: Circle())
                }
            }
            Text("\(option.voters.count)")
                .font(.system(size: 15, weight: .bold))
                .monospacedDigit()
                .contentTransition(.numericText())
                .frame(minWidth: 12)
        }
        .foregroundStyle(words)
        .padding(.leading, option.mine ? 11 : 16)
        .padding(.trailing, 13)
        .padding(.vertical, 8)
        .frame(minHeight: Self.least)
    }
}

extension PollView {
    /// The poll with these answers chosen by us, in place of what we chose
    /// before.
    fileprivate func choosing(_ places: [Int], me: String) -> PollView {
        var poll = self
        for place in options.indices where places.contains(place) != options[place].mine {
            poll.options[place].mine.toggle()
            if options[place].mine {
                poll.options[place].voters.removeAll { $0 == me }
            } else {
                poll.options[place].voters.append(me)
            }
        }
        let voted = options.contains(where: \.mine)
        if voted && places.isEmpty { poll.voters -= 1 }
        if !voted && !places.isEmpty { poll.voters += 1 }
        return poll
    }
}

/// Asks before a poll is closed.
struct ClosesPoll: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var message: MessageView?
    let conversationId: String

    func body(content: Content) -> some View {
        content.confirmationDialog(
            "Close this poll?",
            isPresented: Binding { message != nil } set: { if !$0 { message = nil } },
            titleVisibility: .visible,
            presenting: message
        ) { message in
            Button("Close poll") { Task { await model.closePoll(message, in: conversationId) } }
        } message: { _ in
            Text("Nobody can vote after that, and it can't be opened again.")
        }
    }
}

extension MessageView {
    /// Whoever made a poll can close it, once.
    var canClosePoll: Bool { outgoing && !deleted && poll?.closed == false }
}

/// Who chose what in a poll.
private struct PollVotes: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let poll: PollView

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text("Votes").font(.display(22))
                Spacer()
                Button("Done") { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 20)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    MessageWords(poll.question, poll.questionBlocks, color: Palette.text, font: .system(size: 17, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 4)
                    ForEach(Array(poll.options.enumerated()), id: \.offset) { _, option in
                        KitLabel(option.text, trailing: "\(option.voters.count)")
                        KitCard { voters(option.voters) }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 20)
            }
        }
        .padding(.top, 20)
        .background(Palette.home.ignoresSafeArea())
        #if os(iOS)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(minWidth: 380, minHeight: 420)
        #endif
    }

    @ViewBuilder
    private func voters(_ names: [String]) -> some View {
        if names.isEmpty {
            Text("Nobody")
                .font(.system(size: 16))
                .foregroundStyle(Palette.secondary)
                .padding(.horizontal, 14)
                .padding(.vertical, 14)
        }
        ForEach(Array(names.enumerated()), id: \.element) { i, name in
            if i > 0 { KitSeparator() }
            HStack(spacing: 12) {
                Avatar(title: name, size: 32)
                Text(name == model.account?.username ? "You" : model.name(name))
                    .font(.system(size: 16))
                    .foregroundStyle(Palette.text)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .accessibilityElement(children: .combine)
        }
    }
}

/// A poll as it's made.
struct NewPoll {
    var question = ""
    var answers = ["", ""]
    var multiple = false

    static let limits = pollLimits()

    var filled: [String] {
        answers.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }

    /// Two answers say the same, which nobody could choose between.
    var hasDoubles: Bool {
        Set(filled.map { $0.lowercased() }).count < filled.count
    }

    var isReady: Bool {
        !question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && filled.count >= Int(Self.limits.minOptions) && !hasDoubles
    }

    /// Cuts what's too long, and keeps an empty answer at the end to type the
    /// next one in.
    mutating func tidy() {
        question = Self.cut(question, Self.limits.maxQuestion)
        answers = answers.map { Self.cut($0, Self.limits.maxOption) }
        if answers.last?.isEmpty == false, answers.count < Int(Self.limits.maxOptions) { answers.append("") }
    }

    private static func cut(_ text: String, _ most: UInt32) -> String {
        guard text.unicodeScalars.count > Int(most) else { return text }
        var cut = String.UnicodeScalarView()
        cut.append(contentsOf: text.unicodeScalars.prefix(Int(most)))
        return String(cut)
    }
}

/// Asks a chat to choose: a question, and 2 to 10 answers.
struct NewPollSheet: View {
    @Environment(\.dismiss) private var dismiss
    let send: (NewPoll) -> Void
    @State private var poll = NewPoll()
    /// The answer being typed; -1 is the question.
    @FocusState private var typing: Int?

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text("New poll").font(.display(22))
                Spacer()
                Button("Cancel") { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 20)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    KitLabel("Question")
                    KitCard {
                        field("What do you want to ask?", text: $poll.question, place: -1)
                    }
                    KitLabel("Answers")
                    KitCard {
                        ForEach(poll.answers.indices, id: \.self) { i in
                            if i > 0 { KitSeparator() }
                            field("Answer \(i + 1)", text: $poll.answers[i], place: i)
                        }
                    }
                    KitCard {
                        KitToggle("More than one answer", hint: "Everyone can choose several.", isOn: $poll.multiple)
                    }
                    .padding(.top, 4)
                    KitFoot(poll.hasDoubles ? "Two answers are the same." : "Everyone in the chat sees who chose what.")
                }
                .padding(.horizontal, 16)
            }
            Button(action: done) {
                Text("Send poll")
                    .font(.system(size: 17, weight: .bold))
                    .foregroundStyle(poll.isReady ? Palette.ink : Palette.secondary)
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .background(poll.isReady ? Palette.marigold : Palette.line, in: Capsule())
            }
            .buttonStyle(PressScale())
            .disabled(!poll.isReady)
            .keyboardShortcut(.return, modifiers: .command)
            .padding(.horizontal, 16)
        }
        .padding(.vertical, 20)
        .background(Palette.home.ignoresSafeArea())
        .onAppear { typing = -1 }
        .onChange(of: poll.question) { poll.tidy() }
        .onChange(of: poll.answers) { poll.tidy() }
        #if os(iOS)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(minWidth: 420, minHeight: 520)
        #endif
    }

    private func field(_ hint: String, text: Binding<String>, place: Int) -> some View {
        TextField(hint, text: text)
            .textFieldStyle(.plain)
            .font(.system(size: 16))
            .foregroundStyle(Palette.text)
            .focused($typing, equals: place)
            .submitLabel(.next)
            // On to the next one.
            .onSubmit { if place + 1 < poll.answers.count { typing = place + 1 } }
            .padding(.horizontal, 14)
            .frame(minHeight: 50)
    }

    private func done() {
        guard poll.isReady else { return }
        send(poll)
        dismiss()
    }
}
