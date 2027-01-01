import SwiftUI

// The messages that wait for their time, at the end of their chat: dashed
// bubbles that say when they go, or why one didn't. The list of all chats'
// is in LaterView.swift. The Android app has the same (WaitingBubble.kt).

extension LaterMessage {
    /// Its place among the chat's messages. Once it's sent it's one of those,
    /// with the id it has already.
    var row: String { "later-" + id }
}

struct WaitingBubble: View {
    @Environment(AppModel.self) private var model
    let message: LaterMessage
    /// In its thread it doesn't say that it's for one.
    var inThread = false
    let change: WaitingChange

    var body: some View {
        HStack(spacing: 0) {
            // As far from the other side as what's sent.
            Spacer(minLength: 48)
            WaitingWords(message: message, inThread: inThread)
                .asksToDelete(message, change)
                .contentShape(Rectangle())
                #if os(iOS)
                .onLongPressGesture(minimumDuration: 0.43) {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    change.held = message
                }
                #else
                .contextMenu {
                    ForEach(change.ways(for: message, model)) { way in
                        Button(role: way.danger ? .destructive : nil, action: way.action) { Label(way.title, systemImage: way.symbol) }
                    }
                }
                #endif
                .onTapGesture { change.held = message }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { change.held = message }
                .accessibilityActions {
                    ForEach(change.ways(for: message, model)) { Button($0.title, action: $0.action) }
                }
        }
        .padding(.top, 12)
    }
}

/// The bubble itself.
private struct WaitingWords: View {
    let message: LaterMessage
    let inThread: Bool

    static let shape = UnevenRoundedRectangle(
        topLeadingRadius: 22, bottomLeadingRadius: 22, bottomTrailingRadius: 8, topTrailingRadius: 22, style: .continuous
    )

    private var color: Color { message.problem == nil ? Palette.waits : Palette.danger }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            VStack(alignment: .leading, spacing: 4) {
                if message.threadRoot != nil, !inThread {
                    Label(message.alsoInChat ? "In a thread and the chat" : "In a thread", systemImage: "arrow.turn.down.right")
                        .font(.caption.weight(.semibold))
                        .opacity(0.8)
                }
                if let reply = message.replyTo { QuotedReply(reply: reply) }
                LaterWords(message: message)
            }
            // Keeps the room for the foot, which is at the other side.
            foot.hidden()
        }
        .overlay(alignment: .bottomTrailing) { foot }
        .foregroundStyle(Palette.text)
        .padding(.leading, 14)
        .padding(.trailing, 13)
        .padding(.top, 8)
        .padding(.bottom, 7)
        .overlay {
            Self.shape.strokeBorder(color.opacity(0.62), style: StrokeStyle(lineWidth: 1.5, dash: [3, 1.5]))
        }
    }

    /// When it goes, or why it can't.
    private var foot: some View {
        // "Tomorrow" is "Today" once it's midnight.
        TimelineView(.everyMinute) { now in
            HStack(spacing: 5) {
                if message.silent {
                    Image(systemName: "bell.slash").fontWeight(.semibold).accessibilityLabel("Without a sound")
                }
                Image(systemName: message.problem == nil ? "clock" : "exclamationmark.triangle")
                    .fontWeight(.semibold)
                    .accessibilityHidden(true)
                Text(message.problem?.inShort(missed: message.sendAtMs <= now.date.ms) ?? dayAndTime(message.sendAtMs))
                    // One, but for the largest text.
                    .lineLimit(2)
                    .multilineTextAlignment(.trailing)
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(color)
        }
    }
}

/// What a message that waits says: its text, or its poll. Links do nothing
/// yet, and nobody can vote: it isn't sent.
struct LaterWords: View {
    let message: LaterMessage

    var body: some View {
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
            MessageParts(text: message.text, blocks: message.blocks, color: Palette.text, font: .body)
                .foregroundStyle(Palette.text)
                .tint(Palette.text)
                .allowsHitTesting(false)
        }
    }
}

extension LaterProblem {
    /// Why it doesn't go by itself, and what to do about it.
    var words: String {
        switch self {
        case .late: "It didn't go out: none of your devices was on and online at its time. Send it now, or pick another time."
        case .newSafetyNumber: "Their safety number has changed since you wrote this. Compare it first if this is sensitive."
        case .blocked: "You blocked them. Unblock them to send it."
        case .onlyAdmins: "Only admins can send messages in this group now."
        case .fellBehind: "This device fell behind in the chat, so it can't send here."
        case .ended: "The chat has ended, or you're not in it any more."
        }
    }

    /// In a few words, under the message. Something can be in the way before
    /// its time, too.
    fileprivate func inShort(missed: Bool) -> String {
        let why = switch self {
        case .late: Self.wasOff
        case .newSafetyNumber: "new safety number"
        case .blocked: "you blocked them"
        case .onlyAdmins: "only admins can write"
        case .fellBehind: "this device fell behind"
        case .ended: "the chat has ended"
        }
        return (missed ? "Not sent, " : "Won't go, ") + why
    }

    /// An iPhone that's on sends nothing either while Qchat is closed.
    #if os(iOS)
    private static let wasOff = "Qchat was closed"
    #else
    private static let wasOff = "your Mac was off"
    #endif
}

// MARK: - What can be done about it

/// What's being done about a message that waits.
@MainActor
@Observable
final class WaitingChange {
    /// Lifted over the chat, with what can be done about it.
    var held: LaterMessage?
    var rewriting: LaterMessage?
    var retiming: LaterMessage?
    var dropping: LaterMessage?
    /// How many changes were made: whoever lists them reads them again.
    private(set) var made = 0

    struct Way: Identifiable {
        let title: String
        let symbol: String
        var danger = false
        let action: () -> Void

        var id: String { title }
    }

    func ways(for message: LaterMessage, _ model: AppModel) -> [Way] {
        var ways: [Way] = []
        if message.canSend {
            ways.append(Way(title: message.problem == .newSafetyNumber ? "Send anyway" : "Send now", symbol: "arrow.up") { [weak self] in
                self?.make { await model.sendLaterNow(message) }
            })
        }
        ways.append(Way(title: "Change time", symbol: "clock") { [weak self] in self?.retiming = message })
        // A poll can't be edited.
        if message.poll == nil {
            ways.append(Way(title: "Edit", symbol: "pencil") { [weak self] in self?.rewriting = message })
        }
        ways.append(Way(title: "Delete", symbol: "trash", danger: true) { [weak self] in self?.dropping = message })
        return ways
    }

    fileprivate func make(_ change: @escaping @MainActor () async -> Void) {
        Task {
            await change()
            made += 1
        }
    }
}

/// Goes around a chat or a thread: a waiting message that's tapped is lifted
/// over it, with what can be done about it.
struct HoldsWaiting: ViewModifier {
    @Environment(AppModel.self) private var model
    let change: WaitingChange
    var inThread = false

    /// As it is now. Nil once it's gone, sent by then or dropped elsewhere.
    private var held: LaterMessage? {
        guard let held = change.held else { return nil }
        return model.waiting[held.conversationId]?.first { $0.id == held.id }
    }

    func body(content: Content) -> some View {
        content
            // Not for VoiceOver to wander off to.
            .accessibilityHidden(held != nil)
            .overlay {
                if let held { WaitingHeld(message: held, inThread: inThread, change: change, close: close).transition(.opacity) }
            }
            .onChange(of: held == nil) { _, gone in if gone { change.held = nil } }
            .modifier(ChangesWaiting(change: change))
    }

    private func close() {
        withAnimation(.easeOut(duration: 0.2)) { change.held = nil }
    }
}

/// Like a held message that's sent (`MessageHoldOverlay`).
private struct WaitingHeld: View {
    @Environment(AppModel.self) private var model
    let message: LaterMessage
    let inThread: Bool
    let change: WaitingChange
    let close: () -> Void
    @State private var shown = false

    var body: some View {
        ZStack(alignment: .top) {
            HeldGround(close: close)
            // Further up where there isn't room for it all, and on a small
            // screen it scrolls.
            ViewThatFits(in: .vertical) {
                lifted(top: 170)
                lifted(top: 90)
                ScrollView {
                    lifted(top: 60)
                        .padding(.bottom, 20)
                        .background { Color.clear.contentShape(Rectangle()).onTapGesture(perform: close) }
                }
                .scrollIndicators(.hidden)
            }
        }
        .onAppear { shown = true }
        .accessibilityAction(.escape, close)
    }

    private func lifted(top: CGFloat) -> some View {
        VStack(alignment: .trailing, spacing: 10) {
            WaitingWords(message: message, inThread: inThread)
                .background(Palette.chatSheet, in: WaitingWords.shape)
                .shadow(color: .black.opacity(0.18), radius: 15, y: 10)
                .frame(maxWidth: 300, maxHeight: 260, alignment: .trailing)
                .fixedSize(horizontal: false, vertical: true)
                .scaleEffect(shown ? 1.02 : 0.94)
                .animation(.timingCurve(0.2, 0.9, 0.3, 1.2, duration: 0.26), value: shown)
            actions
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.horizontal, 14)
        .padding(.top, top)
    }

    private var actions: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 3) {
                if let problem = message.problem {
                    Text(dayAndTime(message.sendAtMs)).fontWeight(.semibold)
                    Text(problem.words)
                } else {
                    Text(OnTimeCard.note)
                }
            }
            .heldNote()
            let ways = change.ways(for: message, model)
            ForEach(ways) { way in
                HeldRow(way.title, way.symbol, danger: way.danger, last: way.id == ways.last?.id) {
                    close()
                    way.action()
                }
            }
        }
        .heldCard(shown: shown)
    }
}

/// Other words, or another time: what each of them asks for.
struct ChangesWaiting: ViewModifier {
    @Environment(AppModel.self) private var model
    @Bindable var change: WaitingChange

    func body(content: Content) -> some View {
        content
            .sheet(item: $change.rewriting) { message in
                EditMessageSheet(text: message.text) { text in
                    change.make { await model.changeLater(message, text: text) }
                }
            }
            .sheet(item: $change.retiming) { message in
                TimeSheet(use: .sending, picked: message.sendAtMs) { ms in
                    change.make { await model.changeLater(message, at: ms) }
                }
            }
    }
}

extension View {
    /// The question before a waiting message goes. It's asked at the message:
    /// an iPhone points at what this is on.
    func asksToDelete(_ message: LaterMessage, _ change: WaitingChange) -> some View {
        modifier(AsksToDelete(message: message, change: change))
    }
}

private struct AsksToDelete: ViewModifier {
    @Environment(AppModel.self) private var model
    let message: LaterMessage
    let change: WaitingChange

    private var asks: Binding<Bool> {
        Binding(get: { change.dropping?.id == message.id }, set: { if !$0 { change.dropping = nil } })
    }

    func body(content: Content) -> some View {
        content.confirmationDialog("Delete this message?", isPresented: asks, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { change.make { await model.cancelLater(message) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It won't be sent. It goes from your other devices too.")
        }
    }
}
