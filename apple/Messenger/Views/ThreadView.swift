import SwiftUI

/// A thread: which chat, and the message it hangs off.
struct ThreadRef: Identifiable, Hashable {
    let conversationId: String
    let rootId: String

    var id: String { "\(conversationId)/\(rootId)" }
}

/// A thread on its own: the message it hangs off, the replies under it, and
/// a box to reply in. Replies here stay out of the chat, unless they're sent
/// to it too.
struct ThreadView: View {
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    @Environment(\.dismiss) private var dismiss
    let ref: ThreadRef

    @State private var draft = ""
    @State private var keeper = DraftKeeper()
    @State private var editing: MessageView?
    @State private var closingPoll: MessageView?
    @State private var reactingTo: MessageView?
    @State private var tray = AttachmentTray()
    @State private var links = LinkTyping()
    @State private var opened = OpenedAttachment()
    @State private var end = ChatEnd()
    /// The next reply shows in the chat too. Asked for each time.
    @State private var alsoInChat = false
    /// We're sending something from further up: it's to come into sight.
    @State private var followsOurs = false
    @State private var found = Found()
    /// Of the replies that wait for their time.
    @State private var change = WaitingChange()

    private var conversation: ConversationSummary? {
        model.conversations.first { $0.id == ref.conversationId }
    }

    private var messages: [MessageView] {
        model.threads[ref.rootId] ?? []
    }

    private var root: MessageView? {
        messages.first { $0.id == ref.rootId }
    }

    private var replies: [MessageView] {
        messages.filter { $0.id != ref.rootId }
    }

    /// The replies that wait for their time, the next one first.
    private var waiting: [LaterMessage] {
        (model.waiting[ref.conversationId] ?? []).filter { $0.threadRoot == ref.rootId }
    }

    private var isGroup: Bool {
        conversation?.kind == .group
    }

    private var canSend: Bool {
        guard let conversation else { return false }
        return conversation.active && !conversation.leaving && !conversation.fellBehind
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
                MessageScroll(end: end, onTap: { tray.close() }) {
                    LazyVStack(spacing: 0) {
                        let replies = replies
                        if let root {
                            row(root, run: MessageRun())
                            HStack(spacing: 10) {
                                Text(replies.count == 1 ? "1 reply" : "\(replies.count) replies")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.secondary)
                                    .fixedSize()
                                VStack { Divider() }
                            }
                            .padding(.vertical, 12)
                        }
                        ForEach(Array(replies.enumerated()), id: \.element.id) { index, reply in
                            row(reply, run: MessageRun(at: index, in: replies))
                        }
                        ForEach(waiting, id: \.row) { message in
                            WaitingBubble(message: message, inThread: true, change: change)
                        }
                        Color.clear
                            .frame(height: 1)
                            .onAppear { end.inSight = true }
                            .onDisappear { end.inSight = false }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .saysHowFar(found)
                }
                .modifier(StaysAtEnd(end: end) {
                    if model.focus == nil, found.id == nil { proxy.scrollToEnd() }
                })
                .modifier(LooksBack(found: found, messages: messages, isThread: true, proxy: proxy))
                // One more that waits is at the end, if not always the last there.
                .onChange(of: waiting.count) { before, now in
                    guard now > before, model.focus == nil, found.id == nil else { return }
                    proxy.follow(end)
                }
                // And what we send. Others' replies leave whoever reads further
                // up where they are.
                .onChange(of: replies.last(where: \.outgoing)?.id) {
                    guard followsOurs else { return }
                    followsOurs = false
                    proxy.follow(end)
                }
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 0) {
                if alsoInChat { AlsoInChatBar { alsoInChat = false } }
                MessageComposer(
                    text: $draft,
                    placeholder: canSend ? "Reply in thread" : "You can't reply here",
                    tray: tray,
                    mentionable: isGroup ? { await model.mentionable(in: ref.conversationId, thread: true) } : nil,
                    links: links,
                    onSend: { send() },
                    onVoiceNote: sendVoiceNote,
                    onPoll: { poll in
                        let way = nextWay()
                        sends { await model.sendPoll(poll, to: ref.conversationId, replyTo: ref.rootId, inThread: true, way: way) }
                    },
                    more: SendMenu(
                        silently: { send(silent: true) },
                        later: conversation?.vanishMode == true || !tray.isEmpty ? nil : { sendLater(at: $0) },
                        alsoInChat: $alsoInChat
                    )
                )
                }
                .disabled(!canSend)
                .modifier(KeepsDraft(
                    keeper: keeper, conversationId: ref.conversationId, thread: ref.rootId,
                    text: $draft, replyTo: .constant(nil)
                ))
                .messagesFadeBehind(into: Palette.sheet)
                .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { end.bottom = $0 }
            }
            #if os(iOS)
            .aboveMediaSheet(tray)
            #endif
            // On a dark sheet of its own, down to the very bottom. Messages
            // scrolled up go under its rounded top, not past it.
            .background {
                PaperView(
                    paper: appearance.paper(for: ref.conversationId),
                    ink: appearance.ink,
                    pulse: replies.last.map { LivePulse(id: $0.id, outgoing: $0.outgoing) }
                )
                .ignoresSafeArea(edges: .bottom)
            }
            .mask {
                UnevenRoundedRectangle(topLeadingRadius: 30, topTrailingRadius: 30, style: .continuous)
                    .ignoresSafeArea(edges: .bottom)
            }
            .modifier(HoldsWaiting(change: change, inThread: true))
            .sendChoices(tray.choices)
            .asksBeforeLinks()
            .modifier(ClosesPoll(message: $closingPoll, conversationId: ref.conversationId))
            .environment(\.colorScheme, .dark)
            .padding(.top, 6)
            .background { HomeGround().ignoresSafeArea() }
            .navigationTitle(conversation.map { "Thread in \(model.name(of: $0))" } ?? "Thread")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task(id: ref) {
                await model.loadThread(ref)
                await model.markThreadRead(ref)
            }
            .onChange(of: replies.last?.id) { _, _ in
                Task { await model.markThreadRead(ref) }
            }
            .sheet(item: $reactingTo) { message in
                EmojiPicker { emoji in
                    Task { await model.react(to: message, in: ref.conversationId, emoji: emoji) }
                }
            }
            .attachmentViewers($opened)
            .onDisappear {
                if model.openThread != ref { tray.clear() }
            }
            .sheet(item: $editing) { message in
                EditMessageSheet(message: message) { text in
                    Task { await model.edit(message, in: ref.conversationId, text: text) }
                }
            }
        }
        .softEdge()
        #if os(macOS)
        .frame(minWidth: 440, idealWidth: 520, minHeight: 520, idealHeight: 640)
        #endif
    }

    private func row(_ message: MessageView, run: MessageRun) -> some View {
        MessageRow(
            message: message,
            conversationId: ref.conversationId,
            isGroup: isGroup,
            run: run,
            onReact: { emoji in Task { await model.react(to: message, in: ref.conversationId, emoji: emoji) } },
            onMoreReactions: { reactingTo = message },
            onEdit: { editing = message },
            onClosePoll: { closingPoll = message },
            onDelete: { Task { await model.delete(message, in: ref.conversationId) } },
            onOpenAttachment: { opened.open($0, of: message, in: ref.conversationId) },
            found: found
        )
        .equatable()
        .modifier(OverOthers(id: message.id, found: found))
        .onAppear { found.appeared(message.id) }
        .onDisappear { found.disappeared(message.id) }
        .id(message.id)
    }

    /// How the next one goes, with what was asked for it.
    private func nextWay(silent: Bool = false, atMs: Int64? = nil) -> SendWay {
        defer { alsoInChat = false }
        // At the very end, it stays in sight by itself.
        followsOurs = atMs == nil && end.isOff
        return SendWay(silent: silent, atMs: atMs, alsoInChat: alsoInChat)
    }

    private func sendLater(at ms: Int64) {
        let typed = draft
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let way = nextWay(atMs: ms)
        let preview = links.take(for: text)
        draft = ""
        Task {
            let waits = await model.sendLater(text, to: ref.conversationId, replyTo: ref.rootId, inThread: true, preview: preview, way: way)
            if !waits, draft.isEmpty { (draft, alsoInChat) = (typed, way.alsoInChat) }
        }
    }

    private func send(silent: Bool = false) {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let files = tray.take()
        guard !text.isEmpty || !files.isEmpty else { return }
        let preview = links.take(for: text)
        let way = nextWay(silent: silent)
        draft = ""
        if files.isEmpty {
            sends { await model.replyInThread(text, to: ref, preview: preview, way: way) }
        } else {
            sends { await model.sendMedia(files, caption: text, to: ref.conversationId, replyTo: ref.rootId, inThread: true, way: way) }
        }
    }

    private func sendVoiceNote(_ note: VoiceNote) {
        let attachment = MediaPreparation.voiceNote(note)
        let way = nextWay()
        sends { await model.sendMedia([attachment], caption: "", to: ref.conversationId, replyTo: ref.rootId, inThread: true, way: way) }
    }

    /// If nothing came of it, there's nothing to bring into sight either.
    private func sends(_ send: @escaping () async -> Bool) {
        Task { if await !send() { followsOurs = false } }
    }
}

/// What a message answers, quoted over it. Of a reply that shows in the chat
/// too, it says so, and a tap opens the thread.
struct Quote: View {
    let message: MessageView
    /// Nil in the thread itself.
    let openThread: (() -> Void)?

    var body: some View {
        if message.alsoInChat, let openThread {
            VStack(alignment: .leading, spacing: 4) {
                Label("Replied in a thread", systemImage: "arrow.turn.down.right")
                    .font(.caption.weight(.semibold))
                    .opacity(0.8)
                quoted
            }
            .contentShape(Rectangle())
            .onTapGesture(perform: openThread)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
            .accessibilityHint("Opens the thread")
            .accessibilityAction { openThread() }
        } else {
            quoted
        }
    }

    @ViewBuilder
    private var quoted: some View {
        if let reply = message.replyTo { QuotedReply(reply: reply) }
    }
}

struct QuotedReply: View {
    @Environment(AppModel.self) private var model
    let reply: ReplyPreview

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(model.name(reply.sender)).font(.caption.bold())
            Text(reply.text).font(.caption).lineLimit(2)
        }
        .padding(6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }
}

/// Under a message with a thread: who replied, how many, and what's new.
struct ThreadSummaryRow: View {
    @Environment(AppModel.self) private var model
    let thread: ThreadSummary
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                HStack(spacing: -6) {
                    ForEach(thread.participants.reversed(), id: \.self) { name in
                        Avatar(title: name, size: 20)
                            .overlay(Circle().stroke(Palette.sheet, lineWidth: 1.5))
                    }
                }
                Text(thread.replyCount == 1 ? "1 reply" : "\(thread.replyCount) replies")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Palette.marigold)
                if thread.unreadCount > 0 {
                    Circle().fill(Palette.marigold).frame(width: 6, height: 6)
                    Text("\(thread.unreadCount) new")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Palette.marigold)
                } else {
                    Text(shortTime(thread.lastReplyAtMs, today: model.today))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 12)
            .frame(height: 34)
            .overlay(Capsule().strokeBorder(Palette.marigold, lineWidth: 1.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityAddTraits(.isButton)
    }

    private var accessibilityText: String {
        let replies = thread.replyCount == 1 ? "1 reply" : "\(thread.replyCount) replies"
        let new = thread.unreadCount > 0 ? ", \(thread.unreadCount) new" : ""
        return "Thread: \(replies)\(new), from \(thread.participants.map { model.name($0) }.joined(separator: ", "))"
    }
}
