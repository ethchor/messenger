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

/// The messages one saved, in one chat or in all of them, as a list to tick
/// off: first those whose reminder has come, then by the day they're for.
/// What's ticked stays there, for another tap to take it back, and goes once
/// the page is left. A tap on a message opens it where it was said.
struct SavedPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.scenePhase) private var phase
    /// Nil for all chats.
    var conversationId: String?
    /// The title of the page it goes back to.
    let back: String

    @State private var saved: [SavedMessage]?
    @State private var ticked: Set<String> = []
    @State private var changes = 0
    @State private var now = Date.now
    @State private var reminding: SavedMessage?

    private struct Reading: Equatable {
        let conversations: [ConversationSummary]
        let changes: Int
    }

    /// Those for a day, or for now.
    private struct Due: Identifiable {
        let title: String
        var hasCome = false
        var items: [SavedMessage]
        var id: String { title }
    }

    private var groups: [Due] {
        let saved = saved ?? []
        var groups: [Due] = []
        let come = saved.filter { $0.isDue(at: now) }
        if !come.isEmpty { groups.append(Due(title: "Now", hasCome: true, items: come)) }
        let toCome = saved.compactMap { item in item.message.remindAtMs.map { (at: $0, item: item) } }
            .filter { !$0.item.isDue(at: now) }
            .sorted { $0.at < $1.at }
        for (at, item) in toCome {
            let day = dueDay(Date(ms: at), today: now)
            if groups.last?.title == day {
                groups[groups.count - 1].items.append(item)
            } else {
                groups.append(Due(title: day, items: [item]))
            }
        }
        let rest = saved.filter { $0.message.remindAtMs == nil }
        if !rest.isEmpty { groups.append(Due(title: "Any time", items: rest)) }
        return groups
    }

    var body: some View {
        GeometryReader { space in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let saved {
                        ForEach(groups) { group in
                            ListHeading(group.title, isFirst: group.id == groups.first?.id)
                            ForEach(group.items) { row($0, hasCome: group.hasCome) }
                        }
                        if saved.isEmpty {
                            NothingHere(text: "Nothing saved. Hold a message and choose Save to find it here again.")
                        }
                        KitFoot(saved.isEmpty ? foot : Self.hint + foot)
                            .padding(.horizontal, 14)
                            .padding(.top, 18)
                    }
                }
                // Over what's opened from You there's the tab bar.
                .padding(.bottom, conversationId == nil ? 90 : 40)
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
            }
            #if os(iOS)
            .pageHeader {
                BigHeader(title: "Saved", back: back)
                    .padding(.horizontal, 18)
                    .padding(.top, PageTop.button(space.safeAreaInsets.top, atLeast: 24) - space.safeAreaInsets.top)
            }
            #else
            .contentMargins(.top, 10, for: .scrollContent)
            #endif
        }
        .background { Palette.home.ignoresSafeArea() }
        .sensoryFeedback(.impact(weight: .light), trigger: ticked)
        .task(id: Reading(conversations: model.conversations, changes: changes)) {
            // Again as time passes, too: a reminder may have come.
            while !Task.isCancelled {
                now = .now
                if let list = await model.savedMessages(in: conversationId), !Task.isCancelled { saved = list }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .onDisappear(perform: clear)
        .sheet(item: $reminding) { item in
            RemindSheet(message: item.message, conversationId: item.conversationId) { changes += 1 }
        }
        #if os(iOS)
        .onChange(of: phase) { if phase == .background { clear() } }
        .toolbar(.hidden, for: .navigationBar)
        .toolbar(.hidden, for: .tabBar)
        .background(PopGesture())
        #else
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in
            model.tickOffAtOnce(ticked)
        }
        .navigationTitle("Saved messages")
        #endif
    }

    #if os(iOS)
    private static let hint = "Hold a message to set a reminder or to remove it. "
    #else
    private static let hint = "Right-click a message to set a reminder or to remove it. "
    #endif

    private var foot: String {
        let foot = "Only you know what you saved. It's the same on all your devices."
        // Only that there may be some: which chats have any is theirs to say.
        guard conversationId == nil, model.conversations.contains(where: \.locked) else { return foot }
        return foot + " What you saved in a locked chat is in that chat's info."
    }

    private func row(_ item: SavedMessage, hasCome: Bool) -> some View {
        let message = item.message
        return SavedRow(
            message: message,
            source: source(of: item),
            time: message.remindAtMs.map { hasCome ? dueSince($0, today: now) : clockTime(Date(ms: $0)) },
            hasCome: hasCome,
            isTicked: ticked.contains(message.id),
            tick: { withAnimation(.spring(duration: 0.3, bounce: 0.3)) { ticked.formSymmetricDifference([message.id]) } },
            open: { open(item) }
        )
        .contextMenu {
            Button { open(item) } label: { Label("Show in chat", systemImage: "bubble.left") }
            Button { reminding = item } label: { Label(message.remindTitle, systemImage: "bell") }
            Button(role: .destructive) {
                Task {
                    await model.unsave(message.id)
                    changes += 1
                }
            } label: { Label("Remove", systemImage: "bookmark.slash") }
        }
    }

    /// In a chat's own list only who it was: the chat is clear.
    private func source(of item: SavedMessage) -> String {
        let message = item.message
        let who = message.outgoing ? "You" : model.name(message.sender)
        guard conversationId == nil, let chat = model.conversations.first(where: { $0.id == item.conversationId }) else { return who }
        return whoAndWhere(who, ours: message.outgoing, chat: model.name(of: chat), isGroup: chat.kind == .group)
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

    /// What's ticked is done with, here and on the other devices.
    private func clear() {
        let done = ticked
        guard !done.isEmpty else { return }
        Task {
            await model.tickOff(done)
            saved?.removeAll { done.contains($0.message.id) }
            ticked.subtract(done)
        }
    }
}

private extension SavedMessage {
    /// Its reminder has come.
    func isDue(at now: Date) -> Bool { message.remindAtMs.map { Date(ms: $0) <= now } ?? false }
}

private struct SavedRow: View {
    let message: MessageView
    /// Who said it, and where.
    let source: String
    /// When it's for, or since when.
    let time: String?
    let hasCome: Bool
    let isTicked: Bool
    let tick: () -> Void
    let open: () -> Void

    private var detail: Text {
        guard let time, !isTicked else { return Text(source) }
        let when = Text(time)
        return Text(source + ", ") + (hasCome ? when.fontWeight(.semibold).foregroundStyle(Palette.waits) : when)
    }

    var body: some View {
        HStack(alignment: .top, spacing: 15) {
            Button(action: tick) {
                TickCircle(hasCome: hasCome, isTicked: isTicked)
                    // More to hit than there's to see.
                    .padding(9)
                    .contentShape(Rectangle())
                    .padding(-9)
            }
            .buttonStyle(.plain)
            .padding(.top, -1)
            .accessibilityLabel("Done")
            .accessibilityValue(isTicked ? "Ticked" : "Not ticked")
            .accessibilityAddTraits(isTicked ? .isSelected : [])
            Button(action: open) {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(message.poll.map { "Poll: \($0.question)" } ?? message.previewText)
                            .strikethrough(isTicked)
                            .lines(17, 22)
                            .foregroundStyle(isTicked ? Color(light: 0x8C8980, dark: 0x7D7B83) : Palette.text)
                            .lineLimit(3)
                        detail
                            .lines(14, 18)
                            .foregroundStyle(Palette.secondary)
                            .lineLimit(2)
                    }
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if let picture = message.attachments.first(where: \.isVisual) {
                        SmallPicture(attachment: picture, messageId: message.id, maxPixel: 200)
                            .frame(width: 44, height: 44)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .opacity(isTicked ? 0.5 : 1)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .combine)
            .accessibilityHint("Opens it in the chat")
        }
        .padding(.horizontal, 20)
        .padding(.top, 10)
        .padding(.bottom, 11)
    }
}

/// A ring to tick: marigold once it's time.
private struct TickCircle: View {
    let hasCome: Bool
    let isTicked: Bool

    private struct Check: Shape {
        func path(in rect: CGRect) -> Path {
            func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
                CGPoint(x: rect.minX + x / 24 * rect.width, y: rect.minY + y / 24 * rect.height)
            }
            return Path { path in path.addLines([at(5.5, 12.6), at(9.9, 17), at(18.7, 7.4)]) }
        }
    }

    var body: some View {
        ZStack {
            Circle()
                .strokeBorder(hasCome ? Palette.waits : Color(light: 0x8C8980, dark: 0x6C6A72), lineWidth: 2)
                .opacity(isTicked ? 0 : 1)
            Circle()
                .fill(Palette.marigold)
                .overlay(Circle().strokeBorder(Palette.stampLine, lineWidth: 1.5))
                .scaleEffect(isTicked ? 1 : 0.5)
                .opacity(isTicked ? 1 : 0)
            Check()
                .trim(from: 0, to: isTicked ? 1 : 0)
                .stroke(Palette.ink, style: StrokeStyle(lineWidth: 2.2, lineCap: .round, lineJoin: .round))
                .frame(width: 19, height: 19)
        }
        .frame(width: 28, height: 28)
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
