import SwiftUI
#if os(iOS)
import UIKit
import CoreHaptics
#endif

struct ChatView: View {
    #if os(macOS)
    private let wideChat = true
    #else
    @Environment(\.horizontalSizeClass) private var chatSizeClass
    private var wideChat: Bool { chatSizeClass == .regular }
    #endif
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    let conversationId: String

    /// The iPhone since iOS 26: the messages go up under the header, which is
    /// glass. Elsewhere they're on a sheet, with the header above it.
    private var underGlass: Bool {
        if #available(iOS 26, *) { return !wideChat }
        return false
    }
    /// How wide the chat is, and who's in the group: for the header.
    @State private var width: CGFloat = 390
    @State private var people: String?

    @State private var draft = ""
    @State private var replyTo: ReplyPreview?
    @State private var keeper = DraftKeeper()
    @State private var editing: MessageView?
    @State private var closingPoll: MessageView?
    @State private var showInfo = false
    @State private var reactingTo: MessageView?
    @State private var tray = AttachmentTray()
    @State private var links = LinkTyping()
    @State private var opened = OpenedAttachment()
    /// The message being held: its reactions and actions are open over the chat.
    @State private var held: MessageView?
    /// Of the messages that wait for their time.
    @State private var change = WaitingChange()
    @State private var forwardingHeld: MessageView?
    @State private var remindingHeld: MessageView?
    @State private var askingHeld: MessageView?
    @State private var found = Found()
    @State private var reporting: ReportTarget?
    @State private var end = ChatEnd()
    /// The swipe up past the last message.
    @State private var pull = VanishPull()

    @State private var startOverProblem: String?
    /// A call that waits for a yes, since it rings a whole group: whether
    /// it's with video.
    @State private var ringEveryone: Bool?
    /// `@everyone` is a lot of people here: asking before it goes.
    @State private var askingEveryone = false
    @State private var everyoneCount = 0
    @State private var countingEveryone = false
    /// How the message goes that the question is about.
    @State private var everyoneWay = SendWay()

    private var inVanish: Bool { conversation?.vanishMode == true }

    /// Vanish mode is for 1:1 chats still going.
    private var canVanish: Bool {
        conversation?.kind == .direct && canSend && conversation?.blocked == false
    }

    /// Someone whose app takes no calls yet: the core says so when it's tried.
    private var canCall: Bool {
        model.calls.offered && canSend && conversation?.blocked == false
    }

    /// A call going on here without this device.
    private var callGoingOn: CallView? {
        model.calls.offered ? model.calls.elsewhere[conversationId] : nil
    }

    private func call(video: Bool) {
        if conversation?.kind == .group, callGoingOn == nil {
            ringEveryone = video
        } else {
            Task { await model.calls.start(conversationId, video: video) }
        }
    }

    private var conversation: ConversationSummary? {
        model.conversations.first { $0.id == conversationId }
    }

    private var chatName: String {
        conversation.map { model.name(of: $0) } ?? ""
    }

    private var messages: [MessageView] {
        model.messages[conversationId] ?? []
    }

    /// What waits for its time here, the next one first. It's at the end of
    /// the chat, so not under messages from further up.
    private var waiting: [LaterMessage] {
        model.around?.moreAfter == true ? [] : model.waiting[conversationId] ?? []
    }

    /// What the chat ends with: its newest message, and what waits under that.
    private struct Last: Equatable {
        let message: String?
        let waiting: String?
        /// They're in the order of their times: a new one isn't always the last.
        let waits: Int

        var row: String? { waiting ?? message }
    }

    private var last: Last { Last(message: messages.last?.id, waiting: waiting.last?.row, waits: waiting.count) }

    private var canSend: Bool {
        guard let conversation else { return false }
        return conversation.active && !conversation.leaving && !conversation.fellBehind
    }

    private var composerPlaceholder: String {
        guard let conversation else { return "Message" }
        if conversation.fellBehind { return "This device fell behind in this chat" }
        if conversation.leaving { return "Leaving this chat…" }
        if conversation.restored { return "From your backup" }
        if !conversation.active {
            return conversation.kind == .direct ? "This chat has ended" : "You're no longer in this group"
        }
        return "Message"
    }

    private var typingNames: [String] {
        model.typing[conversationId] ?? []
    }

    /// One item in the list: a message, or a vanish-mode note (of a run of
    /// those, only the newest shows).
    @ViewBuilder
    private func messageItem(_ index: Int, _ message: MessageView, isGroup: Bool, fold: VanishFold) -> some View {
        if let note = fold.notes[message.id] {
            // Vanish mode on and off: of a run of these notes
            // only the newest shows.
            if !note.folded {
                VanishNoteRow(text: message.text)
                .id(message.id)
            }
        } else {
        MessageRow(
            message: message,
            conversationId: conversationId,
            isGroup: isGroup,
            run: MessageRun(at: index, in: messages),
            onReply: { replyTo = message.asAnswered },
            onReplyInThread: { openThread(message) },
            onOpenThread: { openThread(message) },
            onReact: { emoji in Task { await model.react(to: message, in: conversationId, emoji: emoji) } },
            onMoreReactions: { reactingTo = message },
            onEdit: { editing = message },
            onClosePoll: { closingPoll = message },
            onDelete: { Task { await model.delete(message, in: conversationId) } },
            onHold: { held = message },
            onOpenAttachment: { opened.open($0, of: message, in: conversationId) },
            found: found
        )
        .equatable()
        .modifier(OverOthers(id: message.id, found: found))
        .onAppear {
            found.appeared(message.id)
            lookFurther(from: index)
        }
        .onDisappear { found.disappeared(message.id) }
        .id(message.id)
        }
    }

    /// Gets more of the chat as one nears the end of what's there of it.
    private func lookFurther(from index: Int) {
        guard let around = model.around else { return }
        let before = index < 10 && around.moreBefore
        guard before || (index >= messages.count - 10 && around.moreAfter) else { return }
        guard before else {
            // What comes below moves nothing.
            Task { await model.lookFurther(before: false) }
            return
        }
        guard !found.looksUp else { return }
        found.looksUp = true
        Task {
            defer { found.looksUp = false }
            await found.atRest()
            // Gone back down meanwhile: it's asked for again up here.
            guard let top = messages.firstIndex(where: { found.inSight.contains($0.id) }), top < 10 else { return }
            // The first in sight may be under the chat's name, unless it's the first of all.
            found.kept = messages[top == 0 ? 0 : min(top + 1, messages.count - 1)].id
            await model.lookFurther(before: true)
            // Used by then, if there was more.
            try? await Task.sleep(for: .milliseconds(100))
            found.kept = nil
        }
    }

    /// The messages, with the vanish pull at their end.
    private var messageList: some View {
        ScrollViewReader { proxy in
            MessageScroll(end: end, onTap: { tray.close() }) {
                LazyVStack(spacing: 0) {
                    let (fold, isGroup) = (VanishFold(messages), conversation?.kind == .group)
                    ForEach(Array(messages.enumerated()), id: \.element.id) { index, message in
                        messageItem(index, message, isGroup: isGroup, fold: fold)
                    }
                    ForEach(waiting, id: \.row) { WaitingBubble(message: $0, change: change) }
                    // Seen when the list is scrolled to its end, where a
                    // swipe up turns vanish mode on or off.
                    Color.clear
                        .frame(height: 1)
                        .onAppear { end.inSight = true }
                        .onDisappear { end.inSight = false }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .saysHowFar(found)
            }
            .simultaneousGesture(
                DragGesture(minimumDistance: 12)
                    .onChanged { value in
                        // Decided once, at the start: at the end of the chat,
                        // and going up more than sideways.
                        if pull.counts == nil {
                            pull.counts = canVanish && end.inSight && model.around == nil && value.translation.height < 0
                                && abs(value.translation.height) > abs(value.translation.width) * 1.5
                        }
                        if pull.counts == true { pull.move(to: -value.translation.height) }
                    }
                    .onEnded { _ in
                        if pull.end() {
                            let on = !inVanish
                            Task { await model.setVanishMode(conversationId, on) }
                        }
                    }
            )
            .overlay(alignment: .bottom) { VanishPullHint(pull: pull, turningOn: !inVanish) }
            .overlay {
                // Not before they're read: a chat that has some isn't empty for a moment.
                if model.messages[conversationId]?.isEmpty == true, waiting.isEmpty, let conversation, conversation.active {
                    VStack(spacing: 14) {
                        ZStack(alignment: .topLeading) {
                            ShapeSticker(kind: .bubble, size: 101, delay: 0.02).offset(x: 11, y: 0)
                            ShapeSticker(kind: .heart, size: 42, delay: 0.22).offset(x: 92, y: -20)
                            ShapeSticker(kind: .sparkle, size: 22, delay: 0.34, phase: -1).offset(x: 0, y: -16)
                        }
                        .frame(width: 140, height: 101, alignment: .bottomLeading)
                        Text("Nothing here yet. Go on, break the ice.")
                            .font(.system(size: 14.5))
                            .foregroundStyle(Palette.text.opacity(0.75))
                        Text(conversation.kind == .direct
                             ? "Only you and \(model.name(of: conversation)) can read what's sent here."
                             : "Only the people in \(conversation.title) can read what's sent here.")
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.secondary)
                            .multilineTextAlignment(.center)
                            .padding(.horizontal, 30)
                    }
                }
            }
            .onChange(of: last) { before, now in
                // One is looked for, or further up.
                guard now.row != nil, model.focus == nil, model.around == nil else { return }
                if before.row != nil { return proxy.follow(end) }
                // The chat just opened: at its end at once, and again when
                // what's in it has its real height.
                proxy.scrollToEnd()
                Task {
                    try? await Task.sleep(for: .milliseconds(150))
                    if model.focus == nil, model.around == nil { proxy.scrollToEnd() }
                }
            }
            .modifier(StaysAtEnd(end: end) {
                if model.focus == nil, found.id == nil { proxy.scrollToEnd() }
            })
            .onChange(of: model.endWanted == conversationId, initial: true) { _, wanted in
                guard wanted else { return }
                model.endWanted = nil
                proxy.follow(end)
            }
            .modifier(LooksBack(found: found, messages: messages, isThread: false, proxy: proxy))
        }
    }

    /// The sheet: the messages, the composer, and the chat's paper.
    private var sheet: some View {
        messageList
        // Letting go of a link after holding its message doesn't open it: the
        // message's own menu is there.
        .asksBeforeLinks(active: held == nil)
        .modifier(ClosesPoll(message: $closingPoll, conversationId: conversationId))
        .underBar {
            if inVanish {
                VanishBanner { Task { await model.setVanishMode(conversationId, false) } }
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 0) {
                if !typingNames.isEmpty {
                    TypingIndicator(names: typingNames.map { model.name($0) }, isGroup: conversation?.kind == .group)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 4)
                        .transition(.opacity)
                }
                composer
            }
            .messagesFadeBehind(into: inVanish ? Palette.vanishSheet : Palette.chatSheet)
            .animation(.easeInOut(duration: 0.2), value: typingNames)
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { end.bottom = $0 }
        }
        #if os(iOS)
        .aboveMediaSheet(tray)
        #endif
        // The messages and the composer sit on a sheet with the chat's
        // paper: light in light mode, dark in dark mode (and in vanish mode).
        .background {
            ZStack {
                inVanish ? Palette.vanishSheet : Palette.chatSheet
                if !inVanish {
                    PaperView(
                        paper: appearance.paper(for: conversationId),
                        ink: appearance.ink,
                        pulse: messages.last.map { LivePulse(id: $0.id, outgoing: $0.outgoing) },
                        background: Palette.chatSheet
                    )
                }
            }
            .ignoresSafeArea(edges: underGlass ? .all : .bottom)
        }
        // Messages scrolled up go under the sheet's rounded top, not past it.
        .mask {
            UnevenRoundedRectangle(topLeadingRadius: underGlass ? 0 : 30, topTrailingRadius: underGlass ? 0 : 30, style: .continuous)
                .ignoresSafeArea(edges: underGlass ? .all : .bottom)
        }
        .padding(.top, underGlass ? 0 : 6)
        // Wide screens: the sheet sits in from the edges, as designed.
        .padding(.horizontal, wideChat ? 16 : 0)
    }

    /// Under the header: no connection, and a call going on here.
    private var notices: some View {
        VStack(spacing: 0) {
            if !model.isOnline {
                Label("No connection. Messages send when you're back", systemImage: "wifi.slash")
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(Color(rgb: 0x5A3E00))
                    .frame(maxWidth: .infinity, minHeight: 40)
                    .background(Color(rgb: 0xFFE3A3), in: Capsule())
                    .padding(.horizontal, 14)
                    .padding(.bottom, 4)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
            if !inVanish { ChatOwes(conversationId: conversationId).opacity(isHolding ? 0 : 1).disabled(isHolding) }
            if let going = callGoingOn {
                CallGoingOn(call: going) { call(video: going.video) }
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
    }

    /// A message is lifted over the chat.
    private var isHolding: Bool { held != nil || change.held != nil }

    /// The sheet with the chat's header and details. Apart from `body`: both
    /// together are more than Xcode 26 can work out in one go.
    private var withHeader: some View {
        sheet
        .outOfReach(held != nil)
        .overlay {
            if let message = held {
                MessageHoldOverlay(
                    message: message,
                    isGroup: conversation?.kind == .group,
                    bubble: message.outgoing ? appearance.ink.bubble : Color.incomingBubble,
                    onBubble: message.outgoing ? appearance.ink.onBubble : Palette.text,
                    react: { emoji in Task { await model.react(to: message, in: conversationId, emoji: emoji) } },
                    more: { reactingTo = message },
                    reply: { replyTo = message.asAnswered },
                    thread: { openThread(message) },
                    forward: { forwardingHeld = message },
                    save: { Task { await toggleSaved(message) } },
                    remind: { remindingHeld = message },
                    info: { askingHeld = message },
                    edit: { editing = message },
                    closePoll: { closingPoll = message },
                    delete: { Task { await model.delete(message, in: conversationId) } },
                    report: model.canReport ? { reporting = ReportTarget(username: message.sender, conversationId: conversationId, message: message) } : nil,
                    close: { withAnimation(.easeOut(duration: 0.2)) { held = nil } }
                )
                .transition(.opacity)
            }
        }
        .modifier(HoldsWaiting(change: change))
        .sendChoices(tray.choices)
        .modifier(HeldSheets(
            conversationId: conversationId, isGroup: conversation?.kind == .group,
            forwarding: $forwardingHeld, reminding: $remindingHeld, asking: $askingHeld
        ))
        .sheet(item: $reporting) { ReportSheet(target: $0) }
        .underBar { notices }
        .animation(.spring(response: 0.4, dampingFraction: 0.8), value: model.isOnline)
        .animation(.spring(response: 0.4, dampingFraction: 0.8), value: callGoingOn == nil)
        // Behind the header: dark in both modes, with the chat's own paper.
        .background {
            Group {
                if inVanish {
                    Palette.vanishHome
                } else {
                    PaperView(paper: appearance.paper(for: conversationId), ink: appearance.ink, still: true, background: Palette.chatGround)
                }
            }
            .environment(\.colorScheme, .dark)
            .ignoresSafeArea()
        }
        .navigationTitle(chatName)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .toolbarBackground(.hidden, for: .navigationBar)
        .toolbarColorScheme(underGlass && !inVanish ? nil : .dark, for: .navigationBar)
        .toolbar(.hidden, for: .tabBar)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .task(id: conversation?.memberCount) { people = await model.people(in: conversationId) }
        #endif
        .toolbar {
            // As designed: by the back button, not in the middle.
            ChatHeaderItem {
                if underGlass {
                    // What the back button and the call buttons leave. Room for
                    // those is kept from the start: they come a moment later,
                    // and where a long name took it they'd be put away in a
                    // menu.
                    AtMost(width: width - (conversation?.kind == .group ? 180 : 212)) {
                        ChatHeader(conversation: conversation, typing: !typingNames.isEmpty, people: people, pill: true) { showInfo = true }
                    }
                } else {
                    ChatHeader(conversation: conversation, typing: !typingNames.isEmpty) { showInfo = true }
                        // Its own size, so the status line isn't cut short.
                        .fixedSize()
                        .environment(\.colorScheme, .dark)
                }
            }
            #if os(iOS)
            // The header names the chat; nothing in the middle as well.
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) }
            #endif
            if canCall {
                CallButtonItems(name: chatName, isGroup: conversation?.kind == .group, tint: underGlass ? Palette.text : nil, call: call)
            }
            #if os(macOS)
            DetailsButtonItem { showInfo.toggle() }
            #endif
        }
        #if os(macOS)
        // The Mac: details as a third column beside the chat.
        // The header shows the name, so not the window title as well.
        .modifier(NoWindowTitle())
        // The chat's grid runs up under the toolbar, as in the sidebar.
        .toolbarBackground(.hidden, for: .windowToolbar)
        .inspector(isPresented: $showInfo) {
            ConversationInfoView(conversationId: conversationId, close: { showInfo = false })
                .inspectorColumnWidth(min: 300, ideal: 340, max: 400)
        }
        #else
        .sheet(isPresented: $showInfo) {
            ConversationInfoView(conversationId: conversationId)
        }
        // From one of its pages to a message of the chat.
        .onChange(of: model.arrivals) { showInfo = false }
        #endif
    }

    var body: some View {
        withHeader
        .sheet(item: threadShown) { ref in
            ThreadView(ref: ref)
        }
        .sheet(item: $reactingTo) { message in
            EmojiPicker { emoji in
                Task { await model.react(to: message, in: conversationId, emoji: emoji) }
            }
        }
        .attachmentViewers($opened)
            .onChange(of: model.replyRequest) { _, id in
                guard let id, let message = model.message(id, in: conversationId) else { return }
                replyTo = message.asAnswered
                model.replyRequest = nil
            }
        // Vanish mode is dark, as on Instagram.
        .modifier(DarkWhen(on: inVanish))
        .animation(.easeInOut(duration: 0.3), value: inVanish)
        .onDisappear {
            Task { await model.closeChat(conversationId) }
        }
        #if os(iOS)
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.userDidTakeScreenshotNotification)) { _ in
            if inVanish { Task { await model.reportScreenshot(conversationId) } }
        }
        #endif
        .task(id: model.pendingCapture?.conversationId) {
            if let capture = model.pendingCapture, capture.conversationId == conversationId {
                model.pendingCapture = nil
                tray.add(capture.source)
            }
        }
        .task(id: conversationId) {
            if canCall { model.calls.warmUp() }
            await model.loadMessages(conversationId)
            await model.markRead(conversationId)
        }
        // Not by how many there are: in a long chat only the last 500 are here,
        // and with a new one they're still that many.
        .onChange(of: messages.last?.id) { _, _ in
            Task { await model.markRead(conversationId) }
        }
        .onDisappear {
            model.setTyping(false, in: conversationId)
            // Full-screen covers (the camera, the photo viewer) also hide the
            // chat; the files stay unless the chat was left.
            if model.selectedConversationId != conversationId { tray.clear() }
        }
        // What waits can be late as time passes, without a word from the server.
        .task(id: waiting.isEmpty) {
            while !waiting.isEmpty, (try? await Task.sleep(for: .seconds(60))) != nil {
                await model.loadMessages(conversationId)
            }
        }
        // Typing indicators expire on their own; look again after a while.
        .task(id: typingNames) {
            guard !typingNames.isEmpty else { return }
            try? await Task.sleep(nanoseconds: 6_500_000_000)
            await model.refreshTyping(conversationId)
        }
        .alert("Call everyone in \(conversation?.title ?? "this group")?", isPresented: ringEveryoneShown, presenting: ringEveryone) { video in
            Button(video ? "Video call" : "Call") { Task { await model.calls.start(conversationId, video: video) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("It rings for everyone who hasn't muted the group.")
        }
        .sheet(item: $editing) { message in
            EditMessageSheet(message: message) { text in
                Task { await model.edit(message, in: conversationId, text: text) }
            }
        }
    }

    private func openThread(_ message: MessageView) {
        model.openThread = ThreadRef(conversationId: conversationId, rootId: message.threadRoot ?? message.id)
    }

    /// The thread open over this chat, if any (a notification can open one too).
    private var threadShown: Binding<ThreadRef?> {
        Binding(
            get: { model.openThread?.conversationId == conversationId ? model.openThread : nil },
            set: { model.openThread = $0 }
        )
    }

    private func toggleSaved(_ message: MessageView) async {
        if message.saved { await model.unsave(message.id) } else { await model.save(message.id, in: conversationId, remindAt: nil) }
    }

    private var ringEveryoneShown: Binding<Bool> {
        Binding(get: { ringEveryone != nil }, set: { if !$0 { ringEveryone = nil } })
    }

    private var composer: some View {
        VStack(spacing: 0) {
            // Someone you blocked: no sending until you unblock them.
            if let conversation, conversation.blocked {
                HStack {
                    Text("You blocked \(model.name(of: conversation)).")
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Unblock") { Task { await model.setBlocked(conversation.title, false) } }
                }
                .font(.subheadline)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            } else if let conversation, conversation.fellBehind || conversation.restored {
                FellBehindCard(direct: conversation.kind == .direct, comesBack: conversation.comesBack,
                               restored: conversation.restored,
                               problem: startOverProblem) {
                    Task {
                        do {
                            try await model.startOver(conversationId)
                        } catch {
                            startOverProblem = error.userMessage
                        }
                    }
                }
            } else {
                composerBody
            }
        }
    }

    private var composerBody: some View {
        VStack(spacing: 0) {
            if let conversation, conversation.kind == .direct, conversation.active {
                WritingToThem(username: conversation.title)
            }
            if let replyTo {
                HStack(spacing: 8) {
                    Image(systemName: "arrowshape.turn.up.left.fill")
                        .foregroundStyle(Palette.marigold)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Replying to \(replyTo.sender == model.account?.username ? "yourself" : model.name(replyTo.sender))")
                            .font(.caption.bold())
                            .foregroundStyle(Palette.marigold)
                        Text(replyTo.text)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer()
                    Button { self.replyTo = nil } label: { Image(systemName: "xmark.circle.fill") }
                        .buttonStyle(.plain)
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 8)
                .padding(.horizontal, 12)
                .background(Color.incomingBubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .padding(.horizontal, 10)
                .padding(.top, 6)
            }
            MessageComposer(
                text: $draft,
                placeholder: composerPlaceholder,
                tray: tray,
                conversationId: conversationId,
                mentionable: conversation?.kind == .group ? { await model.mentionable(in: conversationId) } : nil,
                links: links,
                onSend: { askThenSend() },
                onVoiceNote: sendVoiceNote,
                onPoll: sendPoll,
                more: SendMenu(
                    silently: { askThenSend(SendWay(silent: true)) },
                    later: inVanish || !tray.isEmpty ? nil : { askThenSend(SendWay(atMs: $0)) }
                )
            )
            .confirmationDialog(
                "Notify all \(everyoneCount)?",
                isPresented: $askingEveryone,
                titleVisibility: .visible
            ) {
                Button("Send to everyone") { send(everyoneWay) }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("@everyone notifies everyone here, also those who only hear about mentions.")
            }
        }
        .disabled(!canSend)
        .modifier(TellsTyping(keeper: keeper, conversationId: conversationId, text: $draft))
        .modifier(KeepsDraft(keeper: keeper, conversationId: conversationId, text: $draft, replyTo: $replyTo))
    }

    /// Sends, after a question when `@everyone` is a lot of people.
    private func askThenSend(_ way: SendWay = SendWay()) {
        // Without a sound, it notifies nobody.
        guard conversation?.kind == .group, draft.contains("@"), !way.silent else {
            send(way)
            return
        }
        guard !countingEveryone else { return }
        countingEveryone = true
        Task {
            let people = await model.everyoneToAskAbout(draft, in: conversationId)
            countingEveryone = false
            if let people {
                everyoneCount = people
                everyoneWay = way
                askingEveryone = true
            } else {
                send(way)
            }
        }
    }

    private func send(_ way: SendWay) {
        if way.atMs != nil { return sendLater(way) }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let files = tray.take()
        guard !text.isEmpty || !files.isEmpty else { return }
        let preview = links.take(for: text)
        draft = ""
        let reply = replyTo?.id
        replyTo = nil
        if files.isEmpty {
            Task { await model.send(text, to: conversationId, replyTo: reply, preview: preview, way: way) }
        } else {
            Task { await model.sendMedia(files, caption: text, to: conversationId, replyTo: reply, way: way) }
        }
    }

    private func sendLater(_ way: SendWay) {
        let (typed, answered) = (draft, replyTo)
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let preview = links.take(for: text)
        draft = ""
        replyTo = nil
        Task {
            let waits = await model.sendLater(text, to: conversationId, replyTo: answered?.id, preview: preview, way: way)
            if !waits, draft.isEmpty { (draft, replyTo) = (typed, answered) }
        }
    }

    private func sendVoiceNote(_ note: VoiceNote) {
        let reply = replyTo?.id
        replyTo = nil
        Task { await model.sendMedia([MediaPreparation.voiceNote(note)], caption: "", to: conversationId, replyTo: reply) }
    }

    private func sendPoll(_ poll: NewPoll) {
        let reply = replyTo?.id
        replyTo = nil
        Task { await model.sendPoll(poll, to: conversationId, replyTo: reply) }
    }
}

extension MessageView: Identifiable {}

/// Messages, oldest first, in a scroll view that starts at the newest. The
/// list is at least as tall as the scroll view, so a short chat sits just
/// above the composer: left to the scroll view's bottom anchor, the space
/// above it would become an inset, which macOS 27 covers like the toolbar,
/// hiding the messages under it.
struct MessageScroll<Content: View>: View {
    let end: ChatEnd
    /// A tap on the chat, which puts away what's open under the composer.
    var onTap: () -> Void = {}
    @ViewBuilder var content: Content
    @State private var height: CGFloat = 0

    var body: some View {
        ScrollView {
            content
                .frame(minHeight: height, alignment: .bottom)
                .id(ChatEnd.id)
                .onGeometryChange(for: ChatEnd.Place.self) { list in
                    let (seen, tall) = (list.bounds(of: .scrollView(axis: .vertical)) ?? .zero, list.size.height)
                    return ChatEnd.Place(tall: tall, top: list.frame(in: .global).minY + seen.minY, under: tall - seen.maxY)
                } action: { end.moved(to: $0) }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .defaultScrollAnchor(.bottom)
        #if os(iOS)
        // The keyboard follows a drag down the chat and goes; a tap on the
        // chat (not in the field) puts it away too.
        .scrollDismissesKeyboard(.interactively)
        .simultaneousGesture(TapGesture().onEnded {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            onTap()
        })
        #else
        .simultaneousGesture(TapGesture().onEnded(onTap))
        #endif
    }
}

/// Where the end of a chat is. Not a state of the chat's: those lay its
/// messages out again when they change, which puts their end in and out of
/// sight, and so on without end.
@Observable
final class ChatEnd {
    /// The whole list, whose end is the chat's.
    static let id = "messages"

    /// How tall the messages are, where the room for them starts in the
    /// window, and how much of them is below it.
    struct Place: Equatable {
        var tall: CGFloat = 0
        var top: CGFloat = 0
        var under: CGFloat = 0
    }

    /// The newest message is in sight.
    @ObservationIgnored var inSight = false {
        didSet { if !inSight { left = .now } }
    }
    /// When it went out of sight, which may be just before what covers it is
    /// known to have grown.
    @ObservationIgnored private(set) var left = Date.distantPast
    /// Where the chat ends and what's under it starts, in the window.
    var bottom: CGFloat = 0
    @ObservationIgnored private var place = Place()
    /// How often something may have taken the chat off its very end.
    private(set) var shifts = 0

    /// From further off than this SwiftUI doesn't keep a chat at its end.
    var isOff: Bool { abs(place.under) > 0.5 }

    func moved(to now: Place) {
        let before = place
        place = now
        // Further up, whoever reads there stays there.
        guard abs(before.under) < 4 else { return }
        let (grew, went) = (now.tall - before.tall, now.under - before.under)
        // A bar over the chat comes or goes, or a message grew and the end is
        // off by just that, so nobody scrolled.
        if abs(now.top - before.top) > 0.01 || (abs(grew) > 0.5 && abs(went - grew) < 0.9) { shifts += 1 }
    }
}

extension ScrollViewProxy {
    /// To the very end of a chat or a thread. SwiftUI mostly keeps it there by
    /// itself, as messages grow, a bar comes or the keyboard opens, but not
    /// from more than half a point short of it. The last message is further
    /// off: there's room under it, and the list's height is rounded.
    func scrollToEnd() { scrollTo(ChatEnd.id, anchor: .bottom) }

    /// There with something new at the end. From further up that takes a
    /// second time, once the list has changed: in a long chat the oldest
    /// message goes as a new one comes, and SwiftUI then stays where it is.
    @MainActor
    func follow(_ end: ChatEnd) {
        let wasOff = end.isOff
        withAnimation(.easeOut(duration: 0.2)) { scrollToEnd() }
        guard wasOff else { return }
        Task { withAnimation(.easeOut(duration: 0.2)) { scrollToEnd() } }
    }
}

/// Keeps the end of a chat in sight as what's under it grows (a longer text,
/// files, the keyboard, or the card that takes its place), and at its very
/// end where SwiftUI lets go of it: as a message gets its link's preview, a
/// reaction or a reply, and as a bar over the chat comes or goes.
struct StaysAtEnd: ViewModifier {
    let end: ChatEnd
    let scroll: () -> Void
    @State private var settling: Task<Void, Never>?

    func body(content: Content) -> some View {
        content
            .onChange(of: end.bottom) { before, now in
                if now < before, end.inSight || Date.now.timeIntervalSince(end.left) < 0.5 { stay() }
            }
            .onChange(of: end.shifts) { stay() }
    }

    private func stay() {
        settle()
        // Again once it has stopped growing, with its real room.
        settling?.cancel()
        settling = Task {
            try? await Task.sleep(for: .milliseconds(350))
            if !Task.isCancelled { settle() }
        }
    }

    /// Not where SwiftUI has seen to it: that would undo it until the
    /// keyboard is up.
    private func settle() {
        if end.isOff { withAnimation(.easeOut(duration: 0.2)) { scroll() } }
    }
}

/// Tells the others that we're typing. Not in the chat itself: what reads the
/// text there is drawn again with every letter, and so would all messages be.
private struct TellsTyping: ViewModifier {
    @Environment(AppModel.self) private var model
    let keeper: DraftKeeper
    let conversationId: String
    @Binding var text: String

    func body(content: Content) -> some View {
        content.onChange(of: text) { _, text in
            // Not for what was left here before.
            guard keeper.isTyped(text) else { return }
            model.setTyping(!text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, in: conversationId)
        }
    }
}

/// Where a message sits among consecutive messages from the same person.
struct MessageRun: Equatable {
    var first = true
    var last = true
}

extension MessageRun {
    /// Where `messages[index]` sits in its run.
    init(at index: Int, in messages: [MessageView]) {
        func sameSender(_ a: MessageView, _ b: MessageView) -> Bool {
            !a.system && !b.system && a.outgoing == b.outgoing && a.sender == b.sender
        }
        let message = messages[index]
        let previous = index > 0 ? messages[index - 1] : nil
        let next = index + 1 < messages.count ? messages[index + 1] : nil
        self.init(
            first: previous.map { !sameSender($0, message) } ?? true,
            last: next.map { !sameSender(message, $0) } ?? true
        )
    }
}

/// One message. Drawn again only when there's something else to show: what it
/// does depends on nothing but that.
struct MessageRow: View, Equatable {
    @State private var forwarding = false
    @State private var reporting: ReportTarget?
    @State private var reminding = false
    @State private var asking = false
    @State private var notedCall: NotedCall?
    @State private var retrying = false
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    let message: MessageView
    let conversationId: String
    let isGroup: Bool
    var run = MessageRun()
    /// Quote it in the chat's composer. Nil in a thread.
    var onReply: (() -> Void)?
    var onReplyInThread: (() -> Void)?
    /// Open the thread under it, if it has one. Nil in a thread.
    var onOpenThread: (() -> Void)?
    var onReact: (String?) -> Void
    /// Choose any emoji.
    var onMoreReactions: () -> Void
    var onEdit: () -> Void
    var onClosePoll: () -> Void
    var onDelete: () -> Void
    /// Holding the bubble, where the chat shows its own actions.
    var onHold: (() -> Void)? = nil
    /// Show a photo or video in the viewer, or open a file.
    var onOpenAttachment: (AttachmentView) -> Void = { _ in }
    /// Whether it's the one that was just come to.
    var found: Found?

    static let quickReactions = ["👍", "❤️", "😂", "😮", "😢", "🙏"]
    @State private var heartBurst = 0

    nonisolated static func == (before: MessageRow, now: MessageRow) -> Bool {
        before.message == now.message && before.run == now.run && before.isGroup == now.isGroup
            && before.conversationId == now.conversationId
    }

    private var myReaction: String? {
        message.reactions.first(where: \.mine)?.emoji
    }

    /// Others' messages in groups get a name and an avatar.
    private var showsSender: Bool { isGroup && !message.outgoing }

    var body: some View {
        if message.system {
            ChatNote(text: message.text, open: message.call.map { id in { notedCall = NotedCall(id: id) } })
                .sheet(item: $notedCall) { CallInfoSheet(callId: $0.id) }
        } else {
            HStack(alignment: .bottom, spacing: 6) {
                if message.outgoing {
                    Spacer(minLength: gap)
                    #if os(macOS)
                    hoverActions
                    #endif
                }
                if showsSender {
                    // Only the last of a run carries the avatar; the others keep its place.
                    if run.last {
                        Avatar(title: message.sender, size: 28)
                    } else {
                        Color.clear.frame(width: 28, height: 1)
                    }
                }
                VStack(alignment: message.outgoing ? .trailing : .leading, spacing: 3) {
                    if showsSender && run.first {
                        // Over the words. Their picture is beside the last of the run.
                        Text(model.name(message.sender))
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(model.ink(for: message.sender).color)
                            .lineLimit(1)
                            .padding(.horizontal, 14)
                    }
                    bubble
                        .modifier(LitUp(id: message.id, found: found, outline: outline))
                        // Double-tap: a heart, with a little burst of them.
                        // On a poll, it's someone choosing two answers.
                        .simultaneousGesture(TapGesture(count: 2).onEnded {
                            guard !message.deleted, message.poll == nil else { return }
                            if myReaction != "❤️" { onReact("❤️") }
                            heartBurst += 1
                        })
                        .overlay { HeartBurst(trigger: heartBurst) }
                        .sensoryFeedback(.impact(weight: .light), trigger: heartBurst)
                        .transition(.asymmetric(
                            insertion: .scale(scale: 0.92, anchor: message.outgoing ? .bottomTrailing : .bottomLeading)
                                .combined(with: .offset(y: 14))
                                .combined(with: .opacity),
                            removal: .opacity
                        ))
                    if !message.reactions.isEmpty {
                        reactions
                            .padding(.top, -12)
                            .padding(.horizontal, 10)
                    }
                    if let thread = message.thread, let onOpenThread {
                        ThreadSummaryRow(thread: thread, action: onOpenThread)
                            .padding(.top, 2)
                    }
                }
                if !message.outgoing {
                    #if os(macOS)
                    hoverActions
                    #endif
                    Spacer(minLength: gap)
                }
            }
            .padding(.top, run.first ? 8 : 2)
            #if os(iOS)
            .modifier(SwipeToAct(action: message.deleted ? nil : (onReplyInThread ?? onReply)))
            #else
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            #endif
        }
    }

    #if os(macOS)
    @State private var hovering = false

    /// On the Mac, pointing at a message shows what can be done with it,
    /// beside the bubble: react, reply in a thread, and the rest.
    @ViewBuilder
    private var hoverActions: some View {
        if !message.deleted {
            HStack(spacing: 2) {
                Menu {
                    ForEach(Self.quickReactions, id: \.self) { emoji in
                        Button(emoji) { onReact(emoji) }
                    }
                    Button { onMoreReactions() } label: { Label("More…", systemImage: "face.smiling") }
                } label: {
                    Image(systemName: "face.smiling")
                }
                .help("React")
                if let onReplyInThread {
                    Button(action: onReplyInThread) { Image(systemName: "bubble.left.and.text.bubble.right") }
                        .help("Reply in thread")
                } else if let onReply {
                    Button(action: onReply) { Image(systemName: "arrowshape.turn.up.left") }
                        .help("Reply")
                }
                Menu { menu } label: { Image(systemName: "ellipsis") }
                    .help("More")
            }
            .menuStyle(.button)
            .menuIndicator(.hidden)
            .buttonStyle(.borderless)
            .fixedSize()
            .foregroundStyle(.secondary)
            .padding(.bottom, 4)
            .opacity(hovering ? 1 : 0)
            .allowsHitTesting(hovering)
            .accessibilityHidden(!hovering)
        }
    }
    #endif

    /// Rounded all round, except where it joins the next or previous bubble
    /// from the same person.
    private var bubbleShape: UnevenRoundedRectangle {
        UnevenRoundedRectangle(cornerRadii: bubbleCorners, style: .continuous)
    }

    private var bubbleCorners: RectangleCornerRadii {
        let big: CGFloat = 22
        let small: CGFloat = 8
        let top = run.first ? big : small
        // The corner by the tail stays tight.
        return message.outgoing
            ? RectangleCornerRadii(topLeading: big, bottomLeading: big, bottomTrailing: small, topTrailing: top)
            : RectangleCornerRadii(topLeading: top, bottomLeading: small, bottomTrailing: big, topTrailing: big)
    }

    /// What shows of it, for the ring around it. An album and what was written
    /// with it have one each.
    private var outline: MessageOutline? {
        if isAlbum { return bare ? AlbumStack.outline : nil }
        return bare ? MediaGrid.outline : MessageOutline(corners: bubbleCorners)
    }

    private var visual: [AttachmentView] {
        message.deleted ? [] : message.attachments.filter(\.isVisual)
    }

    private var others: [AttachmentView] {
        message.deleted ? [] : message.attachments.filter { !$0.isVisual }
    }

    private var onlyPictures: Bool {
        !visual.isEmpty && others.isEmpty && message.text.isEmpty && !message.deleted
    }

    /// Pictures alone (not forwarded, not a reply): shown without a bubble.
    private var bare: Bool {
        onlyPictures && !message.forwarded && message.replyTo == nil
    }

    /// Two or more pictures: cards that never have a bubble behind them. What
    /// came with them has its own, and an arrow goes from it to the cards.
    private var isAlbum: Bool { visual.count > 1 }

    /// Pictures with nothing else: the time goes on them.
    private var timeOnPictures: Bool { onlyPictures && (bare || !isAlbum) }

    /// Its poll, which has the time beside the votes.
    private var poll: PollView? { message.deleted ? nil : message.poll }

    /// What stays free beside a bubble. A poll is wider than words.
    private var gap: CGFloat { poll == nil && money == nil ? 48 : 12 }

    /// An expense or a payment, which has the time beside what's ours of it.
    private var money: MoneyView? { message.deleted ? nil : message.money }

    /// A link's card is as wide as a picture; the words keep to it.
    private var hasCard: Bool { message.preview?.fromPage == true && !message.deleted }

    private var textColor: Color { message.outgoing ? appearance.ink.onBubble : Palette.text }

    private func ref(_ attachment: AttachmentView) -> AttachmentRef {
        AttachmentRef(conversationId: conversationId, messageId: message.id, position: attachment.position)
    }

    private var pictures: some View {
        MediaGrid(items: visual, conversationId: conversationId, messageId: message.id, onOpen: onOpenAttachment)
            .overlay(alignment: .bottomTrailing) {
                if timeOnPictures {
                    footer
                        .foregroundStyle(.white)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(.black.opacity(0.4), in: Capsule())
                        .padding(6)
                }
            }
    }

    /// As wide as a picture with one in it, or a link's card; else as its words need.
    private var width: CGFloat? {
        if bare { return isAlbum ? nil : MediaGrid.width }
        return hasCard || (!visual.isEmpty && !isAlbum) ? MediaGrid.columnWidth : nil
    }

    private var arrowColor: Color {
        guard message.outgoing else { return Palette.arrow }
        return appearance.ink == .marigold ? Palette.arrived : appearance.ink.color
    }

    private var bubble: some View {
        parts
            // Hold: the designed reaction pill, lifted bubble and actions (set
            // by the chat); elsewhere, and on the Mac, the system's menu.
            .modifier(HoldOrMenu(onHold: message.deleted ? nil : onHold) { menu })
            .onTapGesture {
                if message.outgoing && message.status == .failed { retrying = true }
            }
            .confirmationDialog("Couldn't send", isPresented: $retrying, titleVisibility: .visible) {
                Button("Try again") {
                    model.sendPendingMedia()
                    Task { await model.syncNow() }
                    model.showToast(model.isOnline ? "Sending" : "It’ll go as soon as you’re online")
                }
                Button("Delete", role: .destructive) { onDelete() }
            } message: {
                Text("It stayed on this device. Try again, or delete it.")
            }
            .sheet(isPresented: $forwarding) {
                ForwardSheet(conversationId: conversationId, message: message)
            }
            .sheet(item: $reporting) { ReportSheet(target: $0) }
            .sheet(isPresented: $reminding) { RemindSheet(message: message, conversationId: conversationId) }
            .sheet(isPresented: $asking) { MessageInfoSheet(message: message, conversationId: conversationId, isGroup: isGroup) }
    }

    @ViewBuilder
    private var parts: some View {
        if isAlbum && !bare {
            VStack(alignment: message.outgoing ? .trailing : .leading, spacing: AlbumArrow.gap) {
                pictures
                    .modifier(RingedPart(outline: AlbumStack.outline))
                card
                    .overlay {
                        AlbumArrow(outgoing: message.outgoing)
                            .stroke(arrowColor, style: StrokeStyle(lineWidth: 3.2, lineCap: .round, lineJoin: .round))
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                    .modifier(RingedPart(outline: MessageOutline(corners: bubbleCorners)))
            }
            #if os(macOS)
            // What can be done with it shows beside it, clear of the arrow.
            .padding(message.outgoing ? .leading : .trailing, 54)
            #endif
        } else {
            card
        }
    }

    /// The bubble and what's on it.
    private var card: some View {
        VStack(alignment: .leading, spacing: 4) {
            if message.forwarded && !message.deleted {
                Label("Forwarded", systemImage: "arrowshape.turn.up.right.fill")
                    .font(.system(size: 12, weight: .semibold))
                    .opacity(0.7)
            }
            Quote(message: message, openThread: onOpenThread)
            if !visual.isEmpty && (bare || !isAlbum) {
                // Nearly to the bubble's edge.
                pictures
                    .padding(.horizontal, bare ? 0 : -9)
                    .padding(.top, bare || message.replyTo != nil ? 0 : -5)
                    .padding(.bottom, timeOnPictures && !bare ? -5 : 0)
            }
            ForEach(others, id: \.position) { attachment in
                if attachment.kind == .voice {
                    VoiceNoteRow(attachment: attachment, ref: ref(attachment), outgoing: message.outgoing)
                } else {
                    FileRow(attachment: attachment, ref: ref(attachment), outgoing: message.outgoing) {
                        onOpenAttachment(attachment)
                    }
                }
            }
            if let preview = message.preview, !message.deleted {
                // Nearly to the bubble's edge, like a picture.
                LinkPreviewView(preview: preview, messageId: message.id, conversationId: conversationId, color: textColor)
                    .padding(.horizontal, -9)
                    .padding(.top, message.replyTo != nil || message.forwarded ? 0 : -3)
                    .padding(.bottom, 2)
                    .task(id: message.id) { model.fillPreview(of: message, in: conversationId) }
            }
            if message.deleted || !message.text.isEmpty {
                // Not selectable: selecting text takes the long press (and
                // the Mac's right-click) that opens the message's menu.
                // The menu has Copy.
                if message.deleted {
                    Text("Message deleted").italic()
                } else if let poll {
                    PollCard(poll: poll, message: message, conversationId: conversationId, colors: PollColors(message: message, ink: appearance.ink)) {
                        footer
                    }
                } else if let money {
                    MoneyCard(money: money, conversationId: conversationId, colors: PollColors(message: message, ink: appearance.ink)) {
                        footer
                    }
                } else {
                    MessageWords(message.text, message.blocks, color: textColor)
                }
            }
            if !timeOnPictures && poll == nil && money == nil {
                footer
            }
        }
        .frame(width: width, alignment: .leading)
        .padding(.leading, bare ? 0 : 14)
        .padding(.trailing, bare ? 0 : 12)
        .padding(.top, bare ? 0 : 8)
        .padding(.bottom, bare ? 0 : 7)
        .foregroundStyle(message.deleted ? Palette.secondary : textColor)
        .background {
            if bare {
                // Pictures on their own: just the cards, no bubble.
                EmptyView()
            } else if message.deleted {
                // Readable in both modes: the sheet's colour, a clear outline.
                bubbleShape.fill(Palette.chatSheet)
                    .overlay(bubbleShape.strokeBorder(Palette.secondary.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
            } else if message.outgoing {
                bubbleShape.fill(appearance.ink.bubble)
            } else {
                bubbleShape.fill(Color.incomingBubble)
            }
        }
    }

    private var footer: some View {
        HStack(spacing: 4) {
            if message.edited && !message.deleted { Text("edited") }
            // Written by Claude for its sender (docs/TEAMS.md).
            if let via = message.via, !message.deleted { Text("with \(via)") }
            // In its thread: it's in the chat as well.
            if message.alsoInChat && onOpenThread == nil { Text("also in the chat") }
            if message.silent && message.outgoing && !message.deleted {
                Image(systemName: "bell.slash.fill").accessibilityLabel("Sent without a sound")
            }
            if message.saved && !message.deleted {
                Image(systemName: "bookmark.fill").accessibilityLabel("Saved")
            }
            if message.outgoing && message.status == .failed {
                Text("Couldn't send. Tap to retry").foregroundStyle(Color(rgb: 0xFF8A7A)).fontWeight(.semibold)
            } else if message.outgoing && message.status == .sending && !model.isOnline {
                Text("Waiting to send")
            } else {
                Text(shortTime(message.sentAtMs, today: model.today))
            }
            statusIcon
        }
        .font(.caption2)
        .opacity(0.7)
    }

    @ViewBuilder
    private var statusIcon: some View {
        switch message.status {
        case .sending:
            Image(systemName: "clock")
        case .failed:
            Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.red)
        case .sent:
            Image(systemName: "checkmark")
                .accessibilityLabel("Sent")
        case .read:
            // Two overlapping ticks.
            HStack(spacing: -5) {
                Image(systemName: "checkmark")
                Image(systemName: "checkmark")
            }
            .fontWeight(.bold)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Read")
        case .received:
            EmptyView()
        }
    }

    @ViewBuilder
    private var menu: some View {
        if !message.deleted {
            if let onReply {
                Button { onReply() } label: { Label("Reply", systemImage: "arrowshape.turn.up.left") }
            }
            if let onReplyInThread {
                Button { onReplyInThread() } label: { Label("Reply in thread", systemImage: "bubble.left.and.text.bubble.right") }
            }
            Menu {
                ForEach(Self.quickReactions, id: \.self) { emoji in
                    Button(emoji) { onReact(emoji) }
                }
                Button { onMoreReactions() } label: { Label("More…", systemImage: "face.smiling") }
                if myReaction != nil {
                    Button("Remove my reaction") { onReact(nil) }
                }
            } label: {
                Label("React", systemImage: "face.smiling")
            }
            if !message.text.isEmpty {
                Button { Clipboard.copy(message.text); model.showToast("Copied") } label: { Label("Copy", systemImage: "doc.on.doc") }
            }
            if !message.vanish && !message.system {
                Button { forwarding = true } label: { Label("Forward", systemImage: "arrowshape.turn.up.right") }
            }
            if message.canBeSaved {
                Button {
                    Task {
                        if message.saved { await model.unsave(message.id) } else { await model.save(message.id, in: conversationId, remindAt: nil) }
                    }
                } label: {
                    Label(message.saved ? "Remove from saved" : "Save", systemImage: message.saved ? "bookmark.fill" : "bookmark")
                }
                Button { reminding = true } label: { Label(message.remindTitle, systemImage: "bell") }
            }
            Button { asking = true } label: { Label("Info", systemImage: "info.circle") }
            if message.outgoing && !message.readBy.isEmpty {
                Text("Read by \(message.readBy.map { model.name($0) }.joined(separator: ", "))")
            }
            if message.outgoing {
                if message.canClosePoll {
                    Button { onClosePoll() } label: { Label("Close poll", systemImage: "lock") }
                }
                // People voted on what a poll says.
                if message.poll == nil && message.money == nil {
                    Button { onEdit() } label: { Label("Edit", systemImage: "pencil") }
                }
                // An expense is deleted from its own page: the card alone changes no balance.
                if message.money == nil { Button(role: .destructive) { onDelete() } label: { Label("Delete for everyone", systemImage: "trash") } }
            } else if model.canReport && !message.system {
                Button(role: .destructive) {
                    reporting = ReportTarget(username: message.sender, conversationId: conversationId, message: message)
                } label: { Label("Report", systemImage: "exclamationmark.bubble") }
            }
        }
    }

    /// On the bubble's lower edge: a tap reacts with the same, or takes ours
    /// back. Any other comes with holding the message.
    private var reactions: some View {
        FlowRow(spacing: 1, hugs: message.outgoing ? .trailing : .leading) {
            ForEach(message.reactions, id: \.emoji) { reaction in
                let names = reaction.usernames.map { model.name($0) }.joined(separator: ", ")
                Button {
                    onReact(reaction.mine ? nil : reaction.emoji)
                } label: {
                    ReactionPill(reaction: reaction)
                        .transition(.scale(scale: 0.4).combined(with: .opacity))
                }
                .buttonStyle(.plain)
                .help(names)
                .accessibilityLabel("\(reaction.emoji) from \(names)")
            }
        }
    }
}

/// An emoji under a message, nearly round on its own, and how many sent it.
private struct ReactionPill: View {
    let reaction: ReactionSummary

    var body: some View {
        HStack(spacing: 3) {
            Text(reaction.emoji).font(.system(size: 15))
            if reaction.count > 1 {
                Text("\(reaction.count)").font(.system(size: 13, weight: .semibold)).monospacedDigit()
            }
        }
        .fixedSize()
        .foregroundStyle(Palette.ink)
        .padding(.horizontal, reaction.count > 1 ? 8 : 5)
        .frame(minWidth: 31)
        .frame(height: 27)
        // Light like the text box, and on the light chat with its hairline.
        .background(Capsule().fill(reaction.mine ? Palette.marigold : Palette.field))
        .overlay(Capsule().strokeBorder(reaction.mine ? .clear : Palette.fieldLine, lineWidth: 1))
        // What keeps it apart from the bubble goes around it, not over it.
        .padding(2.5)
        .background(Capsule().fill(Palette.chatSheet))
        .contentShape(Rectangle().inset(by: -4))
    }
}

/// "alice is typing…" with three pulsing dots.
struct TypingIndicator: View {
    let names: [String]
    let isGroup: Bool

    private var text: String {
        switch names.count {
        case 0: return ""
        case 1: return isGroup ? "\(names[0]) is typing" : "typing"
        case 2: return "\(names[0]) and \(names[1]) are typing"
        default: return "\(names.count) people are typing"
        }
    }

    var body: some View {
        HStack(spacing: 6) {
            TimelineView(.animation(minimumInterval: 0.3)) { context in
                let step = Int(context.date.timeIntervalSinceReferenceDate / 0.3) % 3
                HStack(spacing: 3) {
                    ForEach(0..<3, id: \.self) { index in
                        Circle()
                            .frame(width: 6, height: 6)
                            .opacity(index == step ? 1 : 0.35)
                    }
                }
            }
            Text(text)
                .font(.caption)
        }
        .foregroundStyle(.secondary)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(names.count == 1 ? "\(names[0]) is typing" : "\(names.joined(separator: ", ")) are typing")
    }
}

#if os(iOS)
/// Swipe a message to the right to act on it: in a chat, reply in its thread.
/// The drag is shared with the scroll view and only counts when it's mostly
/// sideways, so scrolling still works.
struct SwipeToAct: ViewModifier {
    let action: (() -> Void)?
    /// Resets by itself when the drag ends or the scroll view takes it over.
    @GestureState private var offset: CGFloat = 0

    private static let trigger: CGFloat = 60

    func body(content: Content) -> some View {
        if let action {
            content
                .offset(x: offset)
                .background(alignment: .leading) {
                    Image(systemName: "bubble.left.and.text.bubble.right")
                        .foregroundStyle(.secondary)
                        .scaleEffect(offset >= Self.trigger ? 1.15 : 0.8)
                        .opacity(Double(min(offset / Self.trigger, 1)))
                        .padding(.leading, 4)
                }
                .animation(.spring(duration: 0.25), value: offset == 0)
                .sensoryFeedback(.impact(weight: .light), trigger: offset >= Self.trigger) { _, armed in armed }
                .simultaneousGesture(
                    DragGesture(minimumDistance: 20)
                        .updating($offset) { value, offset, _ in
                            let x = value.translation.width
                            guard x > 0, x > abs(value.translation.height) * 1.5 else { return }
                            offset = min(x, Self.trigger * 1.4)
                        }
                        .onEnded { value in
                            let x = value.translation.width
                            if x >= Self.trigger, x > abs(value.translation.height) * 1.5 { action() }
                        }
                )
        } else {
            content
        }
    }
}
#endif

/// Forces dark colours while `on`, and leaves the system's choice otherwise.
#if os(macOS)
/// The window's own title off, where the toolbar already names the chat.
struct NoWindowTitle: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15, *) {
            content.toolbar(removing: .title)
        } else {
            content.navigationTitle("")
        }
    }
}
#endif

/// Where the vanish-mode notes ("You turned on vanish mode") are, and how
/// runs of them fold: only the newest of a run shows.
struct VanishFold {
    struct Note {
        /// Hidden: an older note in a run.
        var folded = false
        /// The run's newest note.
        var runEnd = ""
        /// On the newest of a run: how many are folded behind it.
        var hiddenBefore = 0
    }

    private(set) var notes: [String: Note] = [:]

    static func isNote(_ message: MessageView) -> Bool {
        message.system && message.text.hasSuffix("vanish mode") && message.text.contains(" turned ")
    }

    init(_ messages: [MessageView]) {
        var run: [String] = []
        func close() {
            guard let end = run.last else { return }
            for id in run.dropLast() { notes[id] = Note(folded: true, runEnd: end) }
            notes[end] = Note(runEnd: end, hiddenBefore: run.count - 1)
            run = []
        }
        for message in messages {
            if Self.isNote(message) { run.append(message.id) } else { close() }
        }
        close()
    }
}

/// A vanish-mode note, in our dashed pill like the other notes.
struct VanishNoteRow: View {
    let text: String

    var body: some View {
        ChatNote(text: text)
    }
}

struct DarkWhen: ViewModifier {
    let on: Bool
    @Environment(\.colorScheme) private var scheme

    // One branch, so turning vanish mode on or off doesn't rebuild the
    // chat (which lost track of being at the end, and with it the pull).
    func body(content: Content) -> some View {
        content.environment(\.colorScheme, on ? .dark : scheme)
    }
}

/// Over a chat in vanish mode: what it means, and a way out.
struct VanishBanner: View {
    let turnOff: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "eye.slash")
                .foregroundStyle(Palette.vanishAccent)
            VStack(alignment: .leading, spacing: 1) {
                Text("Vanish mode").font(.subheadline.weight(.semibold))
                Text("Seen messages disappear when you close the chat.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button(action: turnOff) {
                Text("Turn off")
                    .font(.system(size: 13.5, weight: .bold))
                    .foregroundStyle(Palette.ink)
                    .padding(.horizontal, 13)
                    .frame(height: 34)
                    .background(Capsule().fill(Palette.vanishAccent))
            }
            .buttonStyle(PressScale())
        }
        .padding(.leading, 14)
        .padding(.trailing, 10)
        .padding(.vertical, 10)
        .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(Palette.vanishAccent.opacity(0.14)))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Palette.vanishAccent.opacity(0.3)))
        .padding(.horizontal, 12)
        .padding(.top, 10)
    }
}

/// Shown while swiping up past the last message: a ring that fills, then
/// "Release".
struct VanishPullHint: View {
    let pull: VanishPull
    let turningOn: Bool

    var body: some View {
        if pull.progress > 0 {
            hint(pull.progress)
                .padding(.bottom, 8)
                // Rises with the finger, then resists.
                .offset(y: -pull.lift)
                .transition(.opacity)
        }
    }

    private func hint(_ progress: CGFloat) -> some View {
        HStack(spacing: 8) {
            ZStack {
                Circle().stroke(.secondary.opacity(0.3), lineWidth: 3)
                Circle()
                    .trim(from: 0, to: progress)
                    .stroke(Palette.vanishAccent, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
            .frame(width: 22, height: 22)
            Text(progress >= 1
                 ? "Release to turn \(turningOn ? "on" : "off") vanish mode"
                 : "Swipe up to turn \(turningOn ? "on" : "off") vanish mode")
                .font(.footnote.weight(.medium))
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.regularMaterial, in: Capsule())
        .scaleEffect(progress >= 1 ? 1.06 : 1)
        .animation(.spring(response: 0.25, dampingFraction: 0.5), value: progress >= 1)
    }
}

/// The vanish pull as it goes. Apart from the chat's own state: only the hint
/// follows the finger, and the messages aren't laid out again for each step.
@MainActor
@Observable
final class VanishPull {
    /// How far it has gone, 0 to 1.
    private(set) var progress: CGFloat = 0
    /// How far the hint has risen.
    private(set) var lift: CGFloat = 0
    /// It counts only if it began at the end of the chat; nil before that's
    /// decided.
    @ObservationIgnored var counts: Bool?
    @ObservationIgnored private var feel = VanishPullFeel()

    func move(to distance: CGFloat) {
        progress = feel.progress(forDistance: distance)
        lift = feel.lift
    }

    /// Let go. Returns whether that was far enough.
    func end() -> Bool {
        let done = counts == true && feel.armed
        if done { feel.latch() }
        counts = nil
        feel.reset()
        withAnimation(.spring(response: 0.3, dampingFraction: 0.7)) { (progress, lift) = (0, 0) }
        return done
    }
}

/// How the vanish pull feels, after Instagram's: a long, deliberate pull
/// (the ring fills over 240 pt of finger travel); the hint lifts 1:1 for the
/// first 45 pt, then stiffly, like a rubber band; light micro-clicks every
/// 12 pt as the tension builds; one crisp snap when it's armed; and on
/// release past it a latch: a hard hit and a short damped rumble. Letting go
/// before the snap does nothing.
struct VanishPullFeel {
    static let threshold: CGFloat = 240
    private static let linear: CGFloat = 45
    private static let tickEvery: CGFloat = 12

    private(set) var armed = false
    /// How far the hint has lifted, with the resistance applied.
    private(set) var lift: CGFloat = 0
    private var lastTick = 0
    #if os(iOS)
    private let ticker = UIImpactFeedbackGenerator(style: .soft)
    private let snapper = UIImpactFeedbackGenerator(style: .rigid)
    #endif

    /// 0 to 1 for a pull of `distance` points.
    mutating func progress(forDistance raw: CGFloat) -> CGFloat {
        let distance = max(0, raw)
        let base = Self.linear
        lift = distance <= base ? distance : base + log(1 + (distance - base)) * (Self.threshold * 0.35) / 5
        let p = min(1, distance / Self.threshold)
        let tick = Int(distance / Self.tickEvery)
        #if os(iOS)
        if tick != lastTick && p < 1 {
            // Ultra-light clicks, a touch firmer as the tension builds.
            ticker.impactOccurred(intensity: 0.3 + 0.25 * p)
            ticker.prepare()
        }
        if p >= 1 && !armed {
            armed = true
            snapper.impactOccurred(intensity: 0.8)
        } else if armed && p < 0.92 {
            armed = false
            ticker.impactOccurred(intensity: 0.5)
        }
        #else
        if p >= 1 { armed = true } else if p < 0.92 { armed = false }
        #endif
        lastTick = tick
        return p
    }

    /// Released past the snap: the latch.
    func latch() {
        #if os(iOS)
        VanishLatch.shared.play()
        #endif
    }

    mutating func reset() {
        armed = false
        lastTick = 0
        lift = 0
    }
}

#if os(iOS)
/// A hard hit (1.0, sharp) and, 30 ms later, an 80 ms damped rumble (0.4,
/// soft): a latch clicking shut. Falls back to a heavy tap.
final class VanishLatch {
    static let shared = VanishLatch()
    private var engine: CHHapticEngine?

    func play() {
        guard CHHapticEngine.capabilitiesForHardware().supportsHaptics else {
            UIImpactFeedbackGenerator(style: .heavy).impactOccurred(intensity: 1)
            return
        }
        do {
            if engine == nil {
                engine = try CHHapticEngine()
                engine?.isAutoShutdownEnabled = true
            }
            try engine?.start()
            let hit = CHHapticEvent(eventType: .hapticTransient, parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: 1),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.8),
            ], relativeTime: 0)
            let rumble = CHHapticEvent(eventType: .hapticContinuous, parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: 0.4),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.2),
            ], relativeTime: 0.03, duration: 0.08)
            let player = try engine?.makePlayer(with: CHHapticPattern(events: [hit, rumble], parameters: []))
            try player?.start(atTime: CHHapticTimeImmediate)
        } catch {
            UIImpactFeedbackGenerator(style: .heavy).impactOccurred(intensity: 1)
        }
    }
}
#endif


/// The top of a chat: their stamp, their name in display type, and what
/// they're doing. Tapping it opens the chat's details.
/// The chat's header in the toolbar: leading, beside the back button. The
/// glass capsule toolbar items get since iOS 26 and macOS 26 is for the
/// iPhone, where the messages go by under it.
#if os(macOS)
/// Chat details, at the far end of the toolbar.
struct DetailsButtonItem: ToolbarContent {
    let toggle: () -> Void

    private var button: some View {
        Button(action: toggle) { Label("Chat details", systemImage: "sidebar.right") }
            .help("Chat details")
    }

    var body: some ToolbarContent {
        if #available(macOS 26, *) {
            ToolbarSpacer(.flexible)
            ToolbarItem(placement: .primaryAction) { button }
        } else {
            ToolbarItem(placement: .primaryAction) { button }
        }
    }
}
#endif

/// Call the other person, or everyone in a group, at the far end of the toolbar.
struct CallButtonItems: ToolbarContent {
    let name: String
    var isGroup = false
    /// Like the back button beside them, where they're on glass.
    var tint: Color?
    let call: (_ video: Bool) -> Void

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            #if os(iOS)
            if isGroup {
                // One button for both: the names of who's in it need the room.
                Menu {
                    Button { call(true) } label: { Label("Video call", systemImage: "video") }
                    Button { call(false) } label: { Label("Voice call", systemImage: "phone") }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "video")
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold))
                    }
                }
                .tint(tint)
                .accessibilityLabel("Call \(name)")
            } else {
                buttons
            }
            #else
            buttons
            #endif
        }
    }

    @ViewBuilder private var buttons: some View {
        button("Video call \(name)", "video") { call(true) }
        button("Call \(name)", "phone") { call(false) }
    }

    private func button(_ label: String, _ symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Label(label, systemImage: symbol) }
            .tint(tint)
            .help(label)
    }
}

struct ChatHeaderItem<Header: View>: ToolbarContent {
    @ViewBuilder var header: Header

    #if os(iOS)
    private let placement = ToolbarItemPlacement.topBarLeading
    #else
    private let placement = ToolbarItemPlacement.navigation
    #endif

    var body: some ToolbarContent {
        if #available(iOS 26, macOS 26, *) {
            ToolbarItem(placement: placement) { header }
                .sharedBackgroundVisibility(.hidden)
        } else {
            ToolbarItem(placement: placement) { header }
        }
    }
}

/// As wide as its content, up to a width: a toolbar asks how wide something
/// wants to be, and takes a long name at its word.
private struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let own = content.sizeThatFits(.unspecified)
        return own.width <= width ? own : content.sizeThatFits(ProposedViewSize(width: max(width, 0), height: nil))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

struct ChatHeader: View {
    @Environment(AppModel.self) private var model
    let conversation: ConversationSummary?
    let typing: Bool
    /// The people in a group, for the line under its name.
    var people: String?
    /// A pill of glass with a round picture, as on the iPhone. There, what's
    /// under the name is only what's worth saying: someone's status, or
    /// nothing at all.
    var pill = false
    let action: () -> Void

    private var name: String { conversation.map { model.name(of: $0) } ?? "" }

    private var status: String {
        guard let conversation else { return "" }
        if !model.isOnline { return "Waiting for network" }
        if typing { return "typing…" }
        if conversation.vanishMode { return "Vanish mode" }
        if conversation.kind == .group { return people ?? "Group" }
        if conversation.restored { return "From your backup" }
        if !conversation.active { return "This chat has ended" }
        return pill ? model.status(conversation.title)?.line() ?? "" : "End-to-end encrypted"
    }

    var body: some View {
        Button(action: action) {
            if pill {
                words
                    // Room for the picture, and after the name.
                    .padding(.leading, 4 + 36 + 7)
                    .padding(.trailing, 16)
                    .frame(height: 44)
                    .modifier(GlassPill())
                    // On the glass, not in it: glass brightens what's in it,
                    // and a photo would come out pale.
                    .overlay(alignment: .leading) { picture(36).padding(.leading, 4) }
                    // The toolbar leaves 12 after the back button.
                    .padding(.leading, -4)
                    .contentShape(Capsule())
            } else {
                HStack(spacing: 10) {
                    picture(40)
                    words
                }
                .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel([name.isEmpty ? "Chat" : name, status].filter { !$0.isEmpty }.joined(separator: ", ") + ". Details")
        .animation(.easeOut(duration: 0.2), value: typing)
    }

    @ViewBuilder private func picture(_ size: CGFloat) -> some View {
        if let conversation {
            Avatar(chat: conversation, size: size, stamp: !pill)
        }
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(name)
                .font(.display(pill ? 17 : 19))
                .displayTracking(pill ? 17 : 19)
                .lineLimit(1)
            if !status.isEmpty {
                Text(status)
                    .font(pill ? .system(size: 12.5) : .caption)
                    .foregroundStyle(typing ? Color(light: 0x2E9E5B, dark: 0x5DD08A) : pill ? Palette.text.opacity(0.75) : Palette.secondary)
                    .lineLimit(1)
                    .contentTransition(.opacity)
            }
        }
        .foregroundStyle(Palette.text)
    }
}

/// The glass under a chat's name. Its own, not the toolbar's, which leaves no
/// room after the name.
private struct GlassPill: ViewModifier {
    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 26, *) {
            content.glassEffect(.regular.interactive(), in: .capsule)
        } else {
            content.background(.regularMaterial, in: Capsule())
        }
        #else
        content
        #endif
    }
}

/// Five hearts that float up and out from the middle of a bubble, then go.
struct HeartBurst: View {
    let trigger: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var start: Date?

    private static let flights: [(CGFloat, CGFloat, Double)] = [(-34, -46, -18), (-10, -60, 8), (14, -54, 20), (34, -40, 30), (0, -30, -6)]

    var body: some View {
        TimelineView(.animation(paused: start == nil)) { context in
            let t = start.map { context.date.timeIntervalSince($0) / 0.9 } ?? 1
            ZStack {
                if t < 1 {
                    ForEach(0..<Self.flights.count, id: \.self) { i in
                        let f = Self.flights[i]
                        let p = min(max(t - Double(i) * 0.04, 0), 1)
                        let ease = 1 - pow(1 - p, 3)
                        Text("❤️")
                            .font(.system(size: 22))
                            .scaleEffect(0.3 + 0.8 * ease)
                            .rotationEffect(.degrees(f.2 * ease))
                            .offset(x: f.0 * ease, y: f.1 * ease)
                            .opacity(p < 0.25 ? p / 0.25 : 1 - (p - 0.25) / 0.75)
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: trigger) { _, _ in
            guard !reduceMotion else { return }
            start = .now
            Task {
                try? await Task.sleep(for: .seconds(1))
                start = nil
            }
        }
    }
}

/// Holding a bubble: the chat's own actions where it sets `onHold` (on
/// iPhone), the system menu otherwise.
struct HoldOrMenu<Menu: View>: ViewModifier {
    let onHold: (() -> Void)?
    @ViewBuilder let menu: Menu

    func body(content: Content) -> some View {
        #if os(iOS)
        if let onHold {
            content.onLongPressGesture(minimumDuration: 0.43) {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                onHold()
            }
        } else {
            content.contextMenu { menu }
        }
        #else
        content.contextMenu { menu }
        #endif
    }
}

/// A held message, as designed: over a blurred scrim, the reaction pill,
/// the bubble lifted, and a card of actions, on the bubble's side.
struct MessageHoldOverlay: View {
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    @Environment(\.colorScheme) private var scheme
    let message: MessageView
    let isGroup: Bool
    let bubble: Color
    let onBubble: Color
    let react: (String?) -> Void
    let more: () -> Void
    let reply: () -> Void
    let thread: () -> Void
    let forward: () -> Void
    /// Saves it, or takes it from the saved ones.
    let save: () -> Void
    let remind: () -> Void
    /// When it was sent, and who has it.
    let info: () -> Void
    let edit: () -> Void
    let closePoll: () -> Void
    let delete: () -> Void
    /// Nil where nobody takes reports.
    var report: (() -> Void)?
    let close: () -> Void

    @State private var shown = false
    /// The words are there to choose from, instead of the actions.
    @State private var selecting = false
    private static let quick = ["❤️", "😂", "👍", "😮", "😢", "🙏"]

    private var dark: Bool { scheme == .dark }
    private var mine: String? { message.reactions.first(where: \.mine)?.emoji }
    private var surface: Color { dark ? Color(rgb: 0x18181B) : .white }

    private var label: String {
        if !message.text.isEmpty { return message.text }
        guard let first = message.attachments.first else { return "Message" }
        switch first.kind {
        case .voice: return "Voice message"
        case .photo: return message.attachments.count > 1 ? "\(message.attachments.count) photos" : "Photo"
        case .video: return "Video"
        default: return first.fileName.isEmpty ? "File" : first.fileName
        }
    }

    var body: some View {
        ZStack(alignment: .top) {
            HeldGround(close: close)

            if selecting {
                lifted(top: 170)
            } else {
                // Further up where there isn't room for every action, and on a
                // small screen they scroll.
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
        }
        .onAppear { shown = true }
        .accessibilityAction(.escape, close)
    }

    /// The message with what can be done about it.
    private func lifted(top: CGFloat) -> some View {
        VStack(alignment: message.outgoing ? .trailing : .leading, spacing: 10) {
            if !selecting { reactionPill.transition(.opacity) }
            words
                .foregroundStyle(onBubble)
                .padding(.vertical, 9)
                .padding(.horizontal, 12)
                .background(bubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .shadow(color: .black.opacity(0.18), radius: 15, y: 10)
                .frame(maxWidth: 300, alignment: message.outgoing ? .trailing : .leading)
                .scaleEffect(shown ? 1.02 : 0.94)
                .animation(.timingCurve(0.2, 0.9, 0.3, 1.2, duration: 0.26), value: shown)
            if !selecting { actionCard }
        }
        .frame(maxWidth: .infinity, alignment: message.outgoing ? .trailing : .leading)
        .padding(.horizontal, 14)
        .padding(.top, top)
    }

    @ViewBuilder private var words: some View {
        #if os(iOS)
        if selecting {
            SelectableWords(text: message.selectable(model, color: UIColor(onBubble)), tint: UIColor(onBubble))
        } else {
            shortWords
        }
        #else
        shortWords
        #endif
    }

    @ViewBuilder private var shortWords: some View {
        if let poll = message.poll {
            PollCard(poll: poll, message: message, conversationId: "", colors: PollColors(message: message, ink: appearance.ink), most: 3) {}
                .allowsHitTesting(false)
        } else if let money = message.money {
            MoneyCard(money: money, conversationId: "", colors: PollColors(message: message, ink: appearance.ink)) {}
                .allowsHitTesting(false)
        } else {
            (message.text.isEmpty ? Text(label) : message.words(model, font: .system(size: 16), color: onBubble))
                .font(.system(size: 16))
                .lineSpacing(2)
                .lineLimit(8)
        }
    }

    private var reactionPill: some View {
        HStack(spacing: 2) {
            ForEach(Array(Self.quick.enumerated()), id: \.element) { i, emoji in
                Button {
                    react(mine == emoji ? nil : emoji)
                    close()
                } label: {
                    Text(emoji)
                        .font(.system(size: 23))
                        .frame(width: 42, height: 42)
                        .background(Circle().fill(mine == emoji ? Palette.marigold.opacity(dark ? 0.16 : 0.42) : .clear))
                }
                .buttonStyle(PressScale())
                .scaleEffect(shown ? 1 : 0.4)
                .animation(.timingCurve(0.3, 1.6, 0.5, 1, duration: 0.34).delay(Double(i) * 0.028), value: shown)
                .accessibilityLabel("React with \(emoji)")
            }
            Button {
                close()
                more()
            } label: {
                Image(systemName: "plus")
                    .font(.system(size: 17, weight: .bold))
                    .foregroundStyle(Palette.text)
                    .frame(width: 42, height: 42)
                    .background(Circle().fill(dark ? Color(rgb: 0x26262B) : Color(rgb: 0xF1EFE8)))
            }
            .buttonStyle(PressScale())
            .scaleEffect(shown ? 1 : 0.4)
            .animation(.timingCurve(0.3, 1.6, 0.5, 1, duration: 0.34).delay(0.2), value: shown)
            .accessibilityLabel("More reactions")
        }
        .padding(5)
        .background(surface, in: Capsule())
        .shadow(color: .black.opacity(0.2), radius: 15, y: 10)
    }

    private var actionCard: some View {
        VStack(spacing: 0) {
            if message.outgoing && !message.readBy.isEmpty {
                Text("Read by \(message.readBy.map { model.name($0) }.joined(separator: ", "))").heldNote()
            }
            row("Reply", "arrowshape.turn.up.left") { reply() }
            if isGroup {
                row("Reply in thread", "arrow.turn.down.right") { thread() }
            }
            if !message.text.isEmpty {
                row("Copy", "doc.on.doc") {
                    Clipboard.copy(message.text)
                    model.showToast("Copied")
                }
                row("Select text", "selection.pin.in.out", closes: false) {
                    withAnimation(.easeOut(duration: 0.2)) { selecting = true }
                }
            }
            if !message.vanish && !message.system {
                row("Forward", "arrowshape.turn.up.right") { forward() }
            }
            if message.canBeSaved {
                row(message.saved ? "Remove from saved" : "Save", message.saved ? "bookmark.fill" : "bookmark") { save() }
                row(message.remindTitle, "bell") { remind() }
            }
            row("Info", "info.circle") { info() }
            if message.canClosePoll {
                row("Close poll", "lock") { closePoll() }
            }
            if message.outgoing && !message.text.isEmpty && message.poll == nil && message.money == nil {
                row("Edit", "pencil") { edit() }
            }
            if message.outgoing && message.money == nil {
                row("Delete for everyone", "trash", danger: true, last: true) { delete() }
            } else if let report, !message.system, !message.outgoing {
                row("Report", "exclamationmark.bubble", danger: true, last: true) { report() }
            }
        }
        .heldCard(shown: shown)
    }

    private func row(_ title: String, _ symbol: String, danger: Bool = false, last: Bool = false, closes: Bool = true, action: @escaping () -> Void) -> some View {
        HeldRow(title, symbol, danger: danger, last: last) {
            if closes { close() }
            action()
        }
    }
}

// MARK: - The parts of a held message, sent or not

/// Over the chat, under what's lifted: a tap puts it back.
struct HeldGround: View {
    @Environment(\.colorScheme) private var scheme
    let close: () -> Void

    var body: some View {
        Button(action: close) {
            Rectangle()
                .fill(.ultraThinMaterial)
                .overlay(scheme == .dark ? Color.black.opacity(0.5) : Color(rgb: 0x17171A).opacity(0.32))
                .ignoresSafeArea()
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Close message menu")
    }
}

extension View {
    /// Not for VoiceOver while something is lifted over it. It has to be one
    /// group: with `accessibilityHidden` alone, touch finds nothing in a chat
    /// any more, even with `false`.
    func outOfReach(_ behind: Bool) -> some View {
        accessibilityElement(children: .contain).accessibilityHidden(behind)
    }
}

/// One of the things to do with it.
struct HeldRow: View {
    let title: String
    let symbol: String
    let danger: Bool
    let last: Bool
    let action: () -> Void

    init(_ title: String, _ symbol: String, danger: Bool = false, last: Bool = false, action: @escaping () -> Void) {
        (self.title, self.symbol, self.danger, self.last, self.action) = (title, symbol, danger, last, action)
    }

    var body: some View {
        Button(action: action) {
            HStack {
                Text(title).font(.system(size: 15.5))
                Spacer()
                Image(systemName: symbol).font(.system(size: 16)).opacity(0.8)
            }
            .foregroundStyle(danger ? Palette.danger : Palette.text)
            .padding(.horizontal, 16)
            .frame(height: 46)
            .contentShape(Rectangle())
            .overlay(alignment: .bottom) {
                if !last { Rectangle().fill(Palette.line).frame(height: 1) }
            }
        }
        .buttonStyle(.plain)
    }
}

extension View {
    /// The card of those, under it.
    func heldCard(shown: Bool) -> some View {
        frame(width: 230)
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .shadow(color: .black.opacity(0.2), radius: 20, y: 12)
            .scaleEffect(shown ? 1 : 0.92, anchor: .top)
            .offset(y: shown ? 0 : -6)
            .opacity(shown ? 1 : 0)
            .animation(.timingCurve(0.2, 0.9, 0.3, 1.1, duration: 0.24), value: shown)
    }

    /// Something to know, over the rows.
    func heldNote() -> some View {
        font(.system(size: 13))
            .foregroundStyle(Palette.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 10)
            .padding(.horizontal, 16)
            .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 1) }
    }
}

/// In place of the composer, in a chat this device fell behind in: it was
/// away longer than the server keeps messages and missed changes to the
/// chat, so it can't follow it any more. Also for a chat from the backup,
/// which this device isn't in yet.
struct FellBehindCard: View {
    let direct: Bool
    /// Another of our devices lets this one back in.
    let comesBack: Bool
    var restored = false
    var problem: String?
    let startAgain: () -> Void

    private var explanation: String {
        if restored {
            return direct
                ? "Your messages are here. Carry on, and new ones go in this chat too."
                : "Your messages are here. Ask someone in the group to add you again to carry on."
        }
        return switch (direct, comesBack) {
        case (true, false):
            "It was away too long and missed changes to this chat. Start it again to carry on: what's here comes along."
        case (false, false):
            "It was away too long and missed changes to this group. Ask someone in it to remove you and add you again."
        case (true, true):
            "It was away too long and missed changes to this chat. Open the app on another of your devices to let it back in, or start the chat again: what's here comes along."
        case (false, true):
            "It was away too long and missed changes to this group. Open the app on another of your devices to let it back in. If that doesn't help, ask someone in the group to remove you and add you again."
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(restored ? "Back from your backup" : "This device fell behind")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(Palette.text)
            Text(explanation)
                .font(.system(size: 14))
                .foregroundStyle(Palette.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if direct {
                Button(action: startAgain) {
                    Text(restored ? "Carry on" : "Start again").font(.system(size: 15, weight: .semibold))
                }
                .buttonStyle(.borderedProminent)
            }
            if let problem {
                Text(problem).font(.footnote).foregroundStyle(Palette.danger)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
    }
}
