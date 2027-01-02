import CoreLocation
import PhotosUI
import SwiftUI

struct ConversationListView: View {
    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(Appearance.self) private var appearance
    @State private var sheet: Sheet?
    @State private var dismissedTips = ChatListTip.dismissed
    #if os(iOS)
    /// The camera or the photos, in a card over the list.
    @State private var taking: MediaSide?
    /// Taken or picked there, for once the card has gone.
    @State private var taken: PendingCapture.Source?
    @State private var picked: [PHAsset] = []
    #else
    @State private var usingCamera = false
    #endif
    /// Taken, and waiting for a chat to go to.
    @State private var captured: PendingCapture.Source?
    /// Which chats the list shows: all, unread, groups, or the archived ones.
    @State private var filter = ChatFilter.all
    private var showingArchived: Bool { filter == .archived }
    /// Looking for chats and messages, from the round magnifier.
    @State private var searching = false
    /// Only messages with this, from the chips under the field.
    @State private var only: SearchKind?
    @State private var held: HeldChat?
    #if os(macOS)
    private let wide = true
    #else
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var wide: Bool { sizeClass == .regular }
    #endif
    @State private var query = ""
    /// The messages that were found.
    @State private var found = MessageSearch()
    private var wish: SearchWish { SearchWish(words: query.trimmingCharacters(in: .whitespaces), only: only) }
    private var inSearch: Bool { searching || !wish.isEmpty }
    /// Pinned chats get cards of their own while nothing narrows the list.
    private var showsPinned: Bool { filter == .all }
    @State private var confirm: ChatConfirm?
    /// Scrolled well down: the title shrinks out of the way.
    @State private var scrolledFar = false
    /// All of the list is on screen, with room to spare.
    @State private var allFits = false
    @AppStorage(ExpensesTab.key) private var expensesTab = false
    #if os(iOS)
    @State private var showsExpenses = false
    #endif

    enum Sheet: String, Identifiable {
        case newChat, newGroup, settings, map, privacy
        var id: String { rawValue }
    }

    var body: some View {
        @Bindable var model = model
        let pins = showsPinned ? model.conversations.filter { $0.pinned && !$0.archived } : []
        let inSearch = inSearch
        let shown = model.conversations.filter { filter.includes($0) && !(showsPinned && $0.pinned) }
        let filterEmpty = shown.isEmpty && !model.conversations.isEmpty && pins.isEmpty
        NavigationSplitView {
            // A locked chat opens only after Face ID, Touch ID or the passcode.
            List(selection: listSelection) {
                #if os(iOS)
                // The recovery key is urgent, so it leads; the other tips
                // wait under the chats instead of pushing them down.
                if let tip = currentTip, tip == .recoveryKey {
                    tipSection(tip)
                }
                #endif
                if model.showsUpdateCard {
                    UpdateCard()
                        .padding(.horizontal, 14)
                        .padding(.bottom, 12)
                        .clearRow()
                }
                if !pins.isEmpty {
                    HStack(alignment: .firstTextBaseline) {
                        Text("Pinned")
                            .font(.display(22))
                            .displayTracking(22)
                            .foregroundStyle(Palette.text)
                            .accessibilityAddTraits(.isHeader)
                        Spacer()
                        Text("Hold a chat to pin it")
                            .font(.system(size: 13.5))
                            .foregroundStyle(Palette.secondary)
                    }
                    .padding(.horizontal, 20)
                    .padding(.bottom, 4)
                    .clearRow()
                    pinnedCards(pins)
                }
                // Plain rows, not section headers and footers: those draw
                // the system's bands over the grid.
                if !model.conversations.isEmpty {
                    listTitle(filter.listTitle, top: pins.isEmpty ? 0 : 14)
                }
                if !model.isOnline {
                    // As in a chat: the design's yellow pill.
                    Label("No connection. Messages send when you're back", systemImage: "wifi.slash")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(Color(rgb: 0x5A3E00))
                        .frame(maxWidth: .infinity, minHeight: 40)
                        .background(Color(rgb: 0xFFE3A3), in: Capsule())
                        .padding(.horizontal, 14)
                        .padding(.top, 6)
                        .clearRow()
                }
                ForEach(shown, id: \.id) { conversation in
                    opening(conversation) { row(conversation) }
                        .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))
                }
                if !model.conversations.isEmpty && !filterEmpty {
                    VStack(spacing: 8) {
                        if showingArchived {
                            Text("Archived chats stay here when new messages come.")
                        }
                        PrivacyLine { sheet = .privacy }
                    }
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(.top, 18)
                    // With room to spare it's at the foot of the screen. This
                    // one keeps its place, so what fits stays the same.
                    .opacity(allFits ? 0 : 1)
                    .accessibilityHidden(allFits)
                    .clearRow()
                }
            }
            // Nothing under this filter: the stickers and words in the
            // middle of the screen, the lock line at the foot.
            .overlay {
                if filterEmpty { Stickers(text: filter.emptyText) }
            }
            .overlay(alignment: .bottom) {
                if filterEmpty || (allFits && !model.conversations.isEmpty) {
                    VStack(spacing: 8) {
                        if showingArchived && !filterEmpty {
                            Text("Archived chats stay here when new messages come.")
                        }
                        PrivacyLine { sheet = .privacy }
                    }
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.secondary)
                    .padding(.bottom, wide ? 10 : 98)
                }
            }
            .overlay {
                if model.conversations.isEmpty {
                    EmptyState(
                        illustration: .chats,
                        title: "No chats yet",
                        accent: "yet",
                        text: "Start one with someone's username. They need to have opened Qchat once."
                    ) {
                        Button("New chat") { sheet = .newChat }
                            .buttonStyle(.marigold)
                    }
                }
            }
            .listStyle(.plain)
            .environment(\.defaultMinListRowHeight, 0)
            .scrollContentBackground(.hidden)
            .background { HomeGround().ignoresSafeArea() }
            // These three are for the list alone, so they come before the
            // header: its filters scroll too. The room kept for the floating
            // tabs pushed them up over the title, and pulling to refresh let
            // them be pulled down.
            .modifier(ScrolledFar(far: $scrolledFar))
            .modifier(AllFits(fits: $allFits))
            #if os(iOS)
            .contentMargins(.bottom, 90, for: .scrollContent)
            #endif
            .refreshable { await model.syncNow() }
            .accessibilityHidden(inSearch)
            .overlay { if inSearch { results } }
            .task(id: wish) { await found.start(wish, in: nil, model) }
            // The header sits on top and the list starts right under it.
            .pageHeader { listHeader }
            #if os(iOS)
            .toolbar(.hidden, for: .navigationBar)
            #endif
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if wide {
                    SidebarTabs { sheet = .map }
                }
            }
            .navigationTitle(showingArchived ? "Archived" : "Chats")
            #if os(macOS)
            .searchable(text: $query, isPresented: $searching, placement: .sidebar, prompt: "Search names and messages")
            #endif
            .environment(\.wideLayout, wide)
            .modifier(SidebarWidth())
            .background {
                // ⌘N new chat, ⌘F search, ⌘1–4 the tabs.
                Group {
                    Button("New chat") { sheet = .newChat }.keyboardShortcut("n", modifiers: [.command, .shift])
                    Button("Search") { withAnimation { searching = true } }.keyboardShortcut("f")
                    Button("Chats") { (model.showingSettings, model.showingExpenses) = (false, false) }.keyboardShortcut("1")
                    Button("Map") { sheet = .map }.keyboardShortcut("2")
                    Button("You") { model.selectedConversationId = nil; model.showingSettings = true }.keyboardShortcut("3")
                    Button("Expenses") { openExpenses() }.keyboardShortcut("4")
                }
                .opacity(0)
                .accessibilityHidden(true)
            }
            .onChange(of: model.composeRequest) { _, _ in sheet = .newChat }
            .chatConfirmation($confirm, model: model)
            .sheet(item: $held) { held in
                if held.reports {
                    ReportSheet(target: ReportTarget(username: held.conversation.title))
                } else {
                    ChatActionsSheet(conversation: held.conversation)
                }
            }
            .toolbar {
                #if os(macOS)
                ToolbarItem(placement: .primaryAction) {
                    MacCameraButton(onMacCamera: { usingCamera = true }) { data in
                        captured = .photo(data)
                    }
                    .help("Take a photo")
                }
                ToolbarItem(placement: .primaryAction) {
                    Button { sheet = .map } label: {
                        Label("Map", systemImage: model.sharedLocations.isEmpty ? "map" : "map.fill")
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    newMenu
                }
                #endif
            }
        } detail: {
            if let id = model.selectedConversationId {
                ChatView(conversationId: id)
                    .id(id)
            } else if model.showingSettings {
                NavigationStack {
                    ReadableWidth {
                        SettingsView()
                    }
                }
            } else if model.showingExpenses {
                NavigationStack { ExpensesHome() }
            } else {
                EmptyState(artwork: .mark, title: "Pick a chat", accent: "chat", text: "Everything here is end-to-end encrypted: only the people in a chat can read it.") {
                    // A Mac sidebar row doesn't grow to fit wrapped text, which
                    // cut a tip to a line, and a card under the list stretched
                    // the window; here there's room.
                    #if os(macOS)
                    if let tip = currentTip {
                        tipCard(tip)
                            .frame(maxWidth: 420)
                            .padding(.top, 20)
                    }
                    #endif
                }
            }
        }
        #if os(iOS)
        .sheet(isPresented: Binding(get: { taking != nil }, set: { if !$0 { taking = nil } }), onDismiss: {
            picked = []
            captured = taken
            taken = nil
        }) {
            MediaSheet(
                side: $taking,
                free: MediaLimits.files - picked.count,
                picked: picked.map(\.localIdentifier),
                onPicked: { asset in
                    if let at = picked.firstIndex(of: asset) { picked.remove(at: at) } else { picked.append(asset) }
                },
                onTaken: { sendTo($0) },
                onNext: { sendTo(.recents(picked)) }
            )
        }
        #endif
        #if os(macOS)
        .sheet(isPresented: $usingCamera) {
            MacCameraView { data in
                // Once the camera window has gone, so the next sheet can come up.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { captured = .photo(data) }
            }
        }
        #endif
        .sheet(isPresented: Binding(get: { captured != nil }, set: { if !$0 { dropCaptured() } })) {
            SendToChatView { id in
                if let captured { model.pendingCapture = PendingCapture(conversationId: id, source: captured) }
                captured = nil
                model.showingSettings = false
                model.selectedConversationId = id
            }
        }
        .onChange(of: model.selectedConversationId) { _, id in
            if id != nil { model.showingSettings = false }
        }
        // To a message, from a page in one of these or from a notification.
        .onChange(of: model.arrivals) {
            sheet = nil
            #if os(iOS)
            showsExpenses = false
            #endif
            model.showingSettings = false
        }
        #if os(iOS)
        .fullScreenCover(isPresented: $showsExpenses) {
            NavigationStack { ExpensesHome(back: "Chats") }
        }
        #endif
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case .newChat:
                NewChatView()
            case .newGroup:
                NavigationStack { NewGroupView() }
            case .settings:
                NavigationStack { SettingsView() }
            case .map:
                PeopleMapView()
            case .privacy:
                PrivacySheet()
            }
        }
    }
}

/// Where there are no chats to show: stickers in the middle, and why.
private struct Stickers: View {
    let text: String

    var body: some View {
        VStack(spacing: 14) {
            ZStack(alignment: .topLeading) {
                ShapeSticker(kind: .bubble, size: 122, delay: 0.02).offset(x: 14, y: 0)
                ShapeSticker(kind: .heart, size: 51, delay: 0.22).offset(x: 112, y: -26)
                ShapeSticker(kind: .sparkle, size: 27, delay: 0.34, phase: -1).offset(x: 0, y: -22)
            }
            .frame(width: 170, height: 122, alignment: .bottomLeading)
            Text(text)
                .font(.system(size: 15))
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 30)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .allowsHitTesting(false)
    }
}

/// The chips over the chat list.
enum ChatFilter: CaseIterable {
    case all, unread, mentions, groups, archived

    var title: String {
        switch self {
        case .all: "All"
        case .unread: "Unread"
        case .mentions: "Mentions"
        case .groups: "Groups"
        case .archived: "Archived"
        }
    }

    var listTitle: String {
        switch self {
        case .all: "Everyone"
        case .unread: "Unread"
        case .mentions: "Mentions"
        case .groups: "Groups"
        case .archived: "Archived"
        }
    }

    var emptyText: String {
        switch self {
        case .all: "No chats here yet."
        case .unread: "All caught up. Go do something fun."
        case .mentions: "Nobody needs you right now."
        case .groups: "No groups yet. Tap + to start one."
        case .archived: "Nothing archived. Swipe a chat left to tuck it away."
        }
    }

    func includes(_ chat: ConversationSummary) -> Bool {
        switch self {
        case .all: !chat.archived
        case .unread: !chat.archived && (chat.unread > 0 || chat.markedUnread)
        // Archived ones too: there's something for you in them.
        case .mentions: chat.unreadForUs > 0
        case .groups: !chat.archived && chat.kind == .group
        case .archived: chat.archived
        }
    }
}

extension ConversationListView {
    #if os(iOS)
    /// On to the chat it's for, once the card has gone.
    private func sendTo(_ source: PendingCapture.Source) {
        taken = source
        taking = nil
    }
    #endif

    /// A line over what's under it in the list.
    private func listTitle(_ title: String, top: CGFloat) -> some View {
        Text(title)
            .font(.display(22))
            .displayTracking(22)
            .foregroundStyle(Palette.text)
            .accessibilityAddTraits(.isHeader)
            .padding(.leading, 20)
            .padding(.top, top)
            .padding(.bottom, 4)
            .clearRow()
    }

    /// A chat's row, here or among what was found: what a tap, a swipe and
    /// holding it do.
    private func opening(_ chat: ConversationSummary, @ViewBuilder _ row: () -> some View) -> some View {
        row()
            .opensChat(chat.id) { open(chat) }
            .chatSwipeActions(chat, model: model, confirm: $confirm)
            .chatActions(chat, confirm: $confirm, held: $held)
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
    }

    /// What was found, in a list of its own over the chats: a search starts at
    /// its top, and after it one is where one was.
    private var results: some View {
        let wish = wish
        let chats = model.conversations.filter { chat in
            // By name it finds the archived ones too.
            only == nil && (wish.words.isEmpty ? !chat.archived : model.isCalled(chat, wish.words))
        }
        return ScrollViewReader { proxy in
            List(selection: listSelection) {
                Color.clear.frame(height: 0).id("top").accessibilityHidden(true).clearRow()
                if !chats.isEmpty {
                    FoundHeading(text: "Chats", isFirst: true, below: 4).clearRow()
                    ForEach(chats, id: \.id) { chat in
                        opening(chat) { FoundChatRow(chat: chat, words: wish.words) }.listRowInsets(EdgeInsets())
                    }
                }
                if !found.hits.isEmpty {
                    FoundHeading(text: "Messages", isFirst: chats.isEmpty).clearRow()
                    ForEach(found.hits) { hit in
                        HitRow(hit: hit, chat: model.conversations.first { $0.id == hit.conversationId }).clearRow()
                    }
                }
                // More come as one gets to the end.
                if let next = found.next {
                    Color.clear
                        .frame(height: 1)
                        .task(id: next) { await found.more(in: nil, model) }
                        .clearRow()
                }
            }
            .onChange(of: wish) { proxy.scrollTo("top", anchor: .top) }
        }
        .overlay {
            // Not before it has looked once: the stickers would only flash up.
            if chats.isEmpty, found.hits.isEmpty, !model.conversations.isEmpty, !found.wish.isEmpty || wish.isEmpty {
                // Nor does it say that there's nothing while it's still looking.
                Stickers(text: wish.isEmpty ? filter.emptyText : found.wish != wish ? "" : found.note ?? wish.nothing(else: "chats or messages"))
            }
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.immediately)
        #if os(iOS)
        .contentMargins(.bottom, 90, for: .scrollContent)
        #endif
        // Words lie on plain ground.
        .background { Palette.home.ignoresSafeArea() }
    }

    /// The big title, the round buttons, and the filter chips.
    private var listHeader: some View {
        VStack(alignment: .leading, spacing: 12) {
            #if os(iOS)
            if searching {
                SearchBar(prompt: "Search names and messages", query: $query) {
                    withAnimation(.easeOut(duration: 0.2)) { (searching, query, only) = (false, "", nil) }
                }
                .padding(.horizontal, 16)
                .transition(.opacity)
            } else {
            HStack(spacing: 8) {
                Text("Chats")
                    .font(.display(wide ? 30 : 34))
                    .displayTracking(wide ? 30 : 34)
                    .foregroundStyle(Palette.text)
                    .scaleEffect(scrolledFar ? 0.62 : 1, anchor: .leading)
                    .animation(.timingCurve(0.2, 0.85, 0.2, 1, duration: 0.32), value: scrolledFar)
                    .accessibilityAddTraits(.isHeader)
                    // Panic wipe: triple-tap the title.
                    .onTapGesture(count: 3) {
                        guard lock.panicWipe else { return }
                        Task {
                            await model.wipeThisDevice()
                            lock.reset()
                        }
                    }
                Spacer()
                RoundButton(systemImage: "magnifyingglass", label: "Search chats") {
                    withAnimation(.easeOut(duration: 0.2)) { searching = true }
                }
                RoundButton(systemImage: "camera", label: "Camera") {
                    // The simulator has no camera: the library stands in.
                    taking = SnapCamera.exists ? .camera : .photos
                }
                newMenu
            }
            .padding(.leading, 20)
            .padding(.trailing, 16)
            }
            #endif
            if inSearch {
                SearchChips(only: $only)
            } else if !model.conversations.isEmpty {
                // It scrolls only if the filters don't fit; on a phone they don't.
                ViewThatFits(in: .horizontal) {
                    filterChips
                    ScrollView(.horizontal, showsIndicators: false) { filterChips }
                        .frame(height: 44)
                }
            }
        }
        .padding(.top, 8)
    }

    /// No chat was picked for it.
    private func dropCaptured() {
        #if os(iOS)
        if case .video(let file) = captured { AppFiles.delete(file) }
        #endif
        captured = nil
    }

    private var filterChips: some View {
        HStack(spacing: wide ? 5 : 8) {
            ForEach(ChatFilter.allCases, id: \.self) { item in
                let chats = count(for: item)
                Group {
                    if wide && item == .mentions {
                        // Short, so all five fit in a sidebar; it lights up instead of counting.
                        FilterChip(title: "@", lit: chats > 0, selected: filter == item) { filter = item }
                            .help(item.title)
                    } else {
                        FilterChip(title: item.title, count: chats, selected: filter == item) { filter = item }
                    }
                }
                .fixedSize()
                .accessibilityLabel(chats > 0 ? "\(item.title), \(chats)" : item.title)
            }
        }
        .padding(.horizontal, wide ? 16 : 20)
        .padding(.vertical, 2)
    }

    /// Opens a chat; a locked one only after Face ID, Touch ID or the passcode.
    /// The list's selection. The Mac draws its own grey band over a
    /// selected row, behind our tile, so there the rows open chats by click
    /// and the list keeps no selection of its own.
    private var listSelection: Binding<String?> {
        #if os(macOS)
        .constant(nil)
        #else
        Binding(
            get: { model.selectedConversationId },
            set: { id in
                guard let id, let chat = model.conversations.first(where: { $0.id == id }) else {
                    model.selectedConversationId = id
                    return
                }
                open(chat)
            }
        )
        #endif
    }

    private func open(_ chat: ConversationSummary) {
        guard chat.locked else {
            model.selectedConversationId = chat.id
            return
        }
        Task {
            if await lock.unlockChat(named: model.name(of: chat)) {
                model.selectedConversationId = chat.id
            }
        }
    }

    /// New chat or new group, behind the marigold +.
    /// Beside the chats where there's room, over them on a phone.
    private func openExpenses() {
        #if os(iOS)
        guard wide else { showsExpenses = true; return }
        #endif
        model.selectedConversationId = nil
        model.showingSettings = false
        model.showingExpenses = true
    }

    private var newMenu: some View {
        Menu {
            Button { sheet = .newChat } label: { Label("New chat", systemImage: "person") }
            Button { sheet = .newGroup } label: { Label("New group", systemImage: "person.3") }
            if !expensesTab {
                Button { openExpenses() } label: { Label("Expenses", systemImage: "indianrupeesign.circle") }
            }
        } label: {
            #if os(iOS)
            RoundButtonFace(systemImage: "plus", filled: true)
            #else
            Label("New", systemImage: "square.and.pencil")
            #endif
        }
        .accessibilityLabel("New")
    }

    /// The number on a chip: unread chats, and archived ones.
    private func count(for item: ChatFilter) -> Int {
        switch item {
        case .unread, .mentions: model.conversations.filter { item.includes($0) }.count
        case .archived: model.conversations.filter(\.archived).count
        case .all, .groups: 0
        }
    }

    /// The suggestion worth showing now, if any.
    private var currentTip: ChatListTip? {
        guard !model.conversations.isEmpty else { return nil }
        let open = ChatListTip.allCases.filter { !dismissedTips.contains($0.rawValue) }
        return open.first { tip in
            switch tip {
            case .recoveryKey: model.unconfirmedRecoveryKey != nil
            case .avatar: model.myProfile == nil
            case .safetyNumbers: model.conversations.contains { $0.kind == .direct && $0.active }
            }
        }
    }

    @ViewBuilder
    private func pinnedCards(_ pins: [ConversationSummary]) -> some View {
        if wide {
            CompactPinnedCards(chats: pins, confirm: $confirm, held: $held) { open($0) }
                .clearRow()
        } else {
            PinnedCards(chats: pins, confirm: $confirm, held: $held) { open($0) }
                .clearRow()
        }
    }

    /// A chat in the list; in a sidebar, the open one sits on a soft tile.
    private func row(_ conversation: ConversationSummary) -> some View {
        let selected = wide && model.selectedConversationId == conversation.id
        let tile: Color = selected ? Color(light: 0xECE9DE, dark: 0x1F1F23) : .clear
        return ConversationRow(conversation: conversation, compact: wide)
            .background(tile, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            // All of it can be held, not just the picture and the words.
            .contentShape(Rectangle())
    }

    /// The recovery-key reminder, the one tip the list still shows.
    private func tipSection(_ tip: ChatListTip) -> some View {
        tipCard(tip)
            .padding(.horizontal, 8)
            .padding(.top, 8)
            .clearRow()
    }

    @ViewBuilder
    private func tipCard(_ tip: ChatListTip) -> some View {
        let dismiss = {
            tip.dismiss()
            dismissedTips = ChatListTip.dismissed
        }
        switch tip {
        case .recoveryKey:
            HelperCard(
                illustration: .key,
                title: "Write down your recovery key",
                text: "Your only way back in on a new device.",
                onDismiss: dismiss
            ) { openSettings("Show it") }
        case .avatar:
            HelperCard(
                art: .avatars([.fox, .panda, .cat], background: appearance.ink.pastel),
                title: "Pick an avatar",
                text: "A drawing and an ink your chats will see.",
                onDismiss: dismiss
            ) { openSettings("Choose") }
        case .safetyNumbers:
            HelperCard(
                illustration: .safety,
                title: "Check your safety numbers",
                text: "Compare in person: if they match, nobody's in the middle.",
                onDismiss: dismiss
            ) { openSettings("Show me") }
        }
    }

    @ViewBuilder
    private func openSettings(_ title: String) -> some View {
        #if os(macOS)
        Button(title) {
            model.selectedConversationId = nil
            model.showingSettings = true
        }
        #else
        Button(title) { sheet = .settings }
        #endif
    }
}

struct ConversationRow: View {
    @Environment(AppModel.self) private var model
    let conversation: ConversationSummary
    /// In a sidebar: smaller, as designed.
    var compact = false

    private var hasUnread: Bool { conversation.unread > 0 }

    /// A group's call we could join. A locked chat keeps this to itself too.
    private var hasCall: Bool { !conversation.locked && model.calls.elsewhere[conversation.id]?.state == .open }

    // Large text, as designed: everything grows with the text size, names
    // and previews get two lines, and at the largest sizes the time drops
    // below the name. Nothing overlaps or shrinks.
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .body) private var nameSize: CGFloat = 17
    @ScaledMetric(relativeTo: .body) private var previewSize: CGFloat = 15
    @ScaledMetric(relativeTo: .footnote) private var metaSize: CGFloat = 13
    @ScaledMetric(relativeTo: .body) private var avatarSize: CGFloat = 54

    private var largest: Bool { typeSize.isAccessibilitySize }

    var body: some View {
        HStack(alignment: largest ? .top : .center, spacing: 14) {
            Avatar(chat: conversation, size: compact ? min(avatarSize * 44 / 54, 64) : min(avatarSize, 72), stamp: true)
            VStack(alignment: .leading, spacing: 3) {
                if largest {
                    titleLine
                    time
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        titleLine
                        Spacer(minLength: 8)
                        time
                    }
                }
                HStack(spacing: 8) {
                    Group {
                        if hasCall {
                            Label("Call going on: tap to join", systemImage: "phone.fill")
                                .labelStyle(CallMark())
                                .foregroundStyle(Palette.goingOn)
                        } else if let draft = conversation.draftInList {
                            (Text("Draft: ").foregroundStyle(Palette.danger).fontWeight(.semibold) + Text(draft))
                                .foregroundStyle(Palette.secondary)
                        } else {
                            Text(model.lastWords(of: conversation))
                                .foregroundStyle(hasUnread ? Palette.text : Palette.secondary)
                                .italic(conversation.lastMessage == nil)
                        }
                    }
                    .font(.system(size: compact ? previewSize * 13.5 / 15 : previewSize, weight: hasUnread || hasCall ? .semibold : .regular))
                    .lineLimit(2)
                    Spacer(minLength: 0)
                    // In a muted chat too: it's for you.
                    if conversation.unreadForUs > 0 {
                        MentionBadge(count: Int(conversation.unreadForUs))
                    }
                    // Muted chats count in grey.
                    if hasUnread {
                        UnreadBadge(count: Int(conversation.unread), muted: conversation.mutedUntilMs != nil)
                    } else if conversation.markedUnread {
                        Circle()
                            .fill(Palette.marigold)
                            .overlay(Circle().strokeBorder(Palette.ink, lineWidth: 1.5))
                            .frame(width: 13, height: 13)
                            .accessibilityLabel("Marked unread")
                    }
                }
            }
        }
        .foregroundStyle(Palette.text)
        .padding(.vertical, 9)
        .padding(.horizontal, compact ? 10 : 4)
        .animation(.spring(duration: 0.34, bounce: 0.4), value: conversation.unread)
    }

    private var titleLine: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(model.name(of: conversation))
                .font(.system(size: compact ? nameSize * 15 / 17 : nameSize, weight: compact ? .bold : .semibold))
                .lineLimit(2)
            if conversation.kind == .direct, let emoji = model.status(conversation.title)?.emoji, !emoji.isEmpty {
                Text(emoji).font(.system(size: metaSize))
            }
            if conversation.locked {
                Image(systemName: "lock.fill").font(.caption).foregroundStyle(Palette.secondary)
            }
            if conversation.later > 0, !conversation.locked {
                Image(systemName: conversation.laterStuck ? "exclamationmark.triangle" : "clock")
                    .font(.caption)
                    .foregroundStyle(conversation.laterStuck ? Palette.danger : Palette.secondary)
                    .accessibilityLabel(conversation.laterStuck ? "A message didn't go out" : "A message waits to go out")
            }
            if conversation.mutedUntilMs != nil {
                Image(systemName: "bell.slash.fill").font(.caption).foregroundStyle(Palette.secondary)
            }
            if conversation.blocked {
                Image(systemName: "hand.raised.fill").font(.caption).foregroundStyle(Palette.secondary)
            }
            if conversation.pinned {
                Image(systemName: "pin.fill")
                    .font(.caption)
                    .foregroundStyle(Palette.secondary)
                    .rotationEffect(.degrees(45))
            }
        }
    }

    private var time: some View {
        Text(shortTime(conversation.lastActivityMs, today: model.today))
            .font(.system(size: metaSize, weight: hasUnread ? .semibold : .regular))
            .foregroundStyle(hasUnread ? AnyShapeStyle(.tint) : AnyShapeStyle(Palette.secondary))
            .fixedSize()
    }
}

/// The phone close to the words, and smaller than they are.
private struct CallMark: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 5) {
            configuration.icon.imageScale(.small)
            configuration.title
        }
    }
}

/// Someone's avatar: their photo, the drawing they picked, or the first
/// letter of their name, on the pastel of their ink. Or a group's.
struct Avatar: View {
    @Environment(AppModel.self) private var model
    private let title: String
    private let group: ConversationSummary?
    private let size: CGFloat
    /// A rounded square with an outline, as in the chat list and headers.
    private let stamp: Bool

    init(title: String, size: CGFloat = 40, stamp: Bool = false) {
        (self.title, group, self.size, self.stamp) = (title, nil, size, stamp)
    }

    /// The group's, or that of the person a 1:1 chat is with.
    init(chat: ConversationSummary, size: CGFloat = 40, stamp: Bool = false) {
        (title, group, self.size, self.stamp) = (chat.title, chat.kind == .group ? chat : nil, size, stamp)
    }

    var body: some View {
        if let group {
            GroupStamp(title: title, look: model.look(of: group), size: size, stamp: stamp)
        } else {
            AvatarFace(
                drawing: AvatarDrawing(named: model.profiles[title]?.avatar),
                ink: model.ink(for: title),
                letter: String(model.name(title).prefix(1)).uppercased(),
                size: size,
                stamp: stamp,
                photo: model.profilePhotos[title]
            )
        }
    }
}

/// A drawing, or a letter, on an ink's pastel; round, or a stamp.
struct AvatarFace: View {
    let drawing: AvatarDrawing?
    let ink: Ink
    let letter: String
    let size: CGFloat
    var stamp = false
    /// A profile photo on this device, shown instead of the drawing.
    var photo: String?

    var body: some View {
        Group {
            if let photo, let image = ProfilePhotoCache.image(at: photo) {
                image
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(stamp ? AnyShape(RoundedRectangle(cornerRadius: size / 3, style: .continuous)) : AnyShape(Circle()))
            } else if let drawing {
                AvatarArt(drawing: drawing, background: ink.pastel, stamp: stamp)
            } else {
                ZStack {
                    if stamp {
                        RoundedRectangle(cornerRadius: size / 3, style: .continuous).fill(ink.pastel)
                    } else {
                        Circle().fill(ink.pastel)
                    }
                    Text(letter)
                        .font(.system(size: size * (stamp ? 0.36 : 0.44), weight: stamp ? .semibold : .medium))
                }
                .foregroundStyle(ink.deep)
            }
        }
        .frame(width: size, height: size)
        .overlay {
            if stamp {
                RoundedRectangle(cornerRadius: size / 3, style: .continuous)
                    .strokeBorder(Palette.stampLine, lineWidth: 1.5)
            }
        }
        .accessibilityHidden(true)
    }
}

/// "14:05" today, "12 Oct" otherwise. What stays on screen passes the model's
/// `today`, to be drawn again when that's over.
func shortTime(_ milliseconds: Int64, today: Date = .now) -> String {
    let date = Date(timeIntervalSince1970: TimeInterval(milliseconds) / 1000)
    if Calendar.current.isDate(date, inSameDayAs: today) {
        return date.formatted(date: .omitted, time: .shortened)
    }
    return date.formatted(.dateTime.day().month(.abbreviated))
}

/// Your own avatar: the drawing you picked, or your initial, on your ink.
struct MyAvatar: View {
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    var size: CGFloat = 40
    var stamp = false

    var body: some View {
        AvatarFace(
            drawing: AvatarDrawing(named: model.myProfile?.avatar),
            ink: appearance.ink,
            letter: String((model.account.map { model.name($0.username) } ?? "?").prefix(1)).uppercased(),
            size: size,
            stamp: stamp,
            photo: model.account.flatMap { model.profilePhotos[$0.username] }
        )
    }
}

#if os(macOS)
/// You, at the foot of the chat list: opens your profile and settings in
/// the window.
struct ProfileRow: View {
    @Environment(AppModel.self) private var model
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                MyAvatar(size: 32)
                VStack(alignment: .leading, spacing: 1) {
                    Text(model.account.map { model.bareName($0.username) } ?? "")
                        .font(.headline)
                        .lineLimit(1)
                    Text(model.isOnline ? "Profile and settings" : "Offline")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "gearshape")
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(selected ? AnyShapeStyle(.tint.opacity(0.15)) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 8))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(8)
        .background(.bar)
        .accessibilityLabel("\(model.account.map { model.bareName($0.username) } ?? "You"): profile and settings")
    }
}
#endif

#if os(iOS)
/// The iPhone's tabs: chats, the map, and you (your profile and settings), and
/// expenses for who wants them there,
/// switched by a floating pill. The pill hides while a chat is open.
struct MainTabs: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var tab = MainTab.chats
    /// The keyboard lies over the pill, which would shine through it.
    @State private var isCovered = false
    @AppStorage(ExpensesTab.key) private var expensesTab = false

    var body: some View {
        if sizeClass == .regular {
            // iPad: the sidebar has the tabs, the chat opens beside it.
            ConversationListView()
        } else {
            phone
        }
    }

    private var phone: some View {
        TabView(selection: $tab) {
            ConversationListView()
                .toolbar(.hidden, for: .tabBar)
                .tag(MainTab.chats)
            PeopleMapView()
                .toolbar(.hidden, for: .tabBar)
                .tag(MainTab.map)
            NavigationStack {
                SettingsView()
            }
            .toolbar(.hidden, for: .tabBar)
            .tag(MainTab.you)
            // Last, whatever its place in the bar: the others stay as they
            // are, with their pages open, when it comes or goes.
            if expensesTab {
                NavigationStack { ExpensesHome() }
                    .toolbar(.hidden, for: .tabBar)
                    .tag(MainTab.expenses)
            }
        }
        // To a chat from somewhere else: a notification, or a page of You.
        .onChange(of: model.selectedConversationId) { _, id in
            if id != nil { tab = .chats }
        }
        .onChange(of: model.arrivals) { tab = .chats }
        .onChange(of: expensesTab) { _, on in
            // It's on You now.
            if !on && tab == .expenses { tab = .you }
        }
        .overlay(alignment: .bottom) {
            if !(tab == .chats && model.selectedConversationId != nil) {
                FloatingTabBar(tab: $tab, tabs: MainTab.shown(expenses: expensesTab), unread: AppModel.badge(model.conversations))
                    .opacity(isCovered ? 0 : 1)
                    .padding(.bottom, 8)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .ignoresSafeArea(.keyboard, edges: .bottom)
        .animation(.spring(duration: 0.36, bounce: 0.2), value: model.selectedConversationId == nil)
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
            // With a keyboard of one's own there's only a bar, lower than the pill.
            guard let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else { return }
            withAnimation(.easeOut(duration: 0.2)) { isCovered = UIScreen.main.bounds.maxY - frame.minY > 150 }
        }
    }
}
#endif

/// Whether Expenses is one of the tabs. If not, it's on You and under +.
enum ExpensesTab {
    static let key = "tabs.expenses"
}

struct ExpensesTabToggle: View {
    @AppStorage(ExpensesTab.key) private var on = false

    var body: some View {
        KitCard {
            KitToggle("Expenses in the tab bar", hint: on ? nil : "It's on You, and under + in Chats", isOn: $on.animation(.spring(duration: 0.36, bounce: 0.2)))
        }
    }
}

/// The places at the foot of the app.
enum MainTab: Hashable {
    case chats, expenses, map, you

    static func shown(expenses: Bool) -> [MainTab] { expenses ? [.chats, .expenses, .map, .you] : [.chats, .map, .you] }

    var title: String {
        switch self {
        case .chats: "Chats"
        case .expenses: "Expenses"
        case .map: "Map"
        case .you: "You"
        }
    }

    var systemImage: String {
        switch self {
        case .chats: "bubble.left.and.bubble.right.fill"
        case .expenses: "indianrupeesign.circle.fill"
        case .map: "map.fill"
        case .you: "person.crop.circle.fill"
        }
    }
}

/// A black pill of tabs: the chosen one is a marigold capsule with its name,
/// the others just icons. Chats carries the unread count. The capsule can be
/// dragged, as in the system's own tab bar: it follows the finger, and the
/// tab it's let go on opens. Android's MainTabBar does the same.
struct FloatingTabBar: View {
    @Binding var tab: MainTab
    let tabs: [MainTab]
    let unread: Int

    /// A finger on the bar. Until it moves, it's a tap.
    private struct Touch: Equatable {
        var x: CGFloat
        var over: MainTab
        var drags = false
    }

    @GestureState(resetTransaction: Transaction(animation: Self.settles)) private var touch: Touch?
    /// How wide each name is. The places are worked out from it, so the
    /// capsule and the tabs move as one.
    @State private var names: [MainTab: CGFloat] = [:]

    private static let settles = Animation.spring(duration: 0.42, bounce: 0.3)
    private static let gap: CGFloat = 2

    private var drags: Bool { touch?.drags == true }
    /// The tab with the capsule.
    private var shown: MainTab { drags ? touch?.over ?? tab : tab }

    private func width(_ item: MainTab, chosen: MainTab) -> CGFloat {
        item == chosen ? 68 + (names[item] ?? 40) : 56
    }

    private func start(of item: MainTab, chosen: MainTab) -> CGFloat {
        tabs.prefix { $0 != item }.reduce(0) { $0 + width($1, chosen: chosen) + Self.gap }
    }

    private func item(at x: CGFloat, chosen: MainTab) -> MainTab {
        tabs.last { x >= start(of: $0, chosen: chosen) } ?? tabs[0]
    }

    /// Where the capsule begins: under its tab, or under the finger, giving a
    /// little past the ends.
    private var capsuleStart: CGFloat {
        guard let touch, touch.drags else { return start(of: tab, chosen: tab) }
        let wide = width(shown, chosen: shown)
        let end = start(of: .you, chosen: shown) + width(.you, chosen: shown) - wide
        let wanted = touch.x - wide / 2
        let kept = min(max(wanted, 0), end)
        return kept + (wanted - kept) * 0.08
    }

    /// You are your own picture.
    @ViewBuilder private func icon(_ item: MainTab) -> some View {
        if item == .you {
            MyAvatar(size: 26)
        } else {
            Image(systemName: item.systemImage).font(.system(size: 18, weight: .semibold))
        }
    }

    private func open(_ item: MainTab) {
        withAnimation(Self.settles) { tab = item }
    }

    private var tracking: some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($touch) { value, touch, transaction in
                let chosen = touch?.drags == true ? touch?.over ?? tab : tab
                let drags = touch?.drags == true || abs(value.translation.width) > 5
                touch = Touch(x: value.location.x, over: item(at: value.location.x, chosen: chosen), drags: drags)
                transaction.animation = .spring(response: 0.26, dampingFraction: 0.78)
            }
            .onEnded { value in
                let dragged = abs(value.translation.width) > 5
                open(item(at: value.location.x, chosen: dragged ? shown : tab))
            }
    }

    var body: some View {
        HStack(spacing: Self.gap) {
            ForEach(tabs, id: \.self) { item in
                let active = item == shown
                HStack(spacing: 8) {
                    icon(item)
                        .overlay(alignment: .topTrailing) {
                            if item == .chats && unread > 0 {
                                Text(unread > 99 ? "99+" : "\(unread)")
                                    .font(.system(size: 11, weight: .bold))
                                    .foregroundStyle(Palette.ink)
                                    .padding(.horizontal, 5)
                                    .frame(minWidth: 18, minHeight: 18)
                                    .background(Capsule().fill(Palette.marigold))
                                    .overlay(Capsule().strokeBorder(Palette.pill, lineWidth: 2))
                                    // Clear of the name, when that's beside it.
                                    .offset(x: active ? 5 : 12, y: -8)
                            }
                        }
                        .frame(width: 28)
                    Text(item.title)
                        .font(.system(size: 15, weight: .semibold))
                        .fixedSize()
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { names[item] = $0 }
                        .opacity(active ? 1 : 0)
                }
                .foregroundStyle(active ? Palette.ink : Color(light: 0xCFCCC2, dark: 0xA3A1A9))
                .padding(.leading, 14)
                .frame(width: width(item, chosen: shown), height: 50, alignment: .leading)
                .scaleEffect(drags && active ? 1.08 : touch?.over == item && !drags ? 0.94 : 1)
                // Not as wide as the name that's hidden, over the next tab.
                .contentShape(.accessibility, Rectangle())
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(item.title)
                .accessibilityValue(item == .chats && unread > 0 ? "\(unread) unread" : "")
                .accessibilityAddTraits(item == tab ? [.isButton, .isSelected] : .isButton)
                .accessibilityAction { open(item) }
            }
        }
        .background(alignment: .leading) {
            Capsule()
                .fill(Palette.marigold)
                .overlay(Capsule().strokeBorder(.white.opacity(drags ? 0.6 : 0), lineWidth: 1))
                .frame(width: width(shown, chosen: shown), height: 50)
                .scaleEffect(drags ? 1.14 : 1)
                .shadow(color: .black.opacity(drags ? 0.35 : 0), radius: 8, y: 3)
                .offset(x: capsuleStart)
        }
        .contentShape(Rectangle())
        .gesture(tracking)
        .sensoryFeedback(.selection, trigger: touch?.over) { old, new in drags && old != nil && new != nil }
        .padding(6)
        .background(Capsule().fill(Palette.pill))
        .overlay(Capsule().strokeBorder(Color(light: 0x141414, dark: 0x2E2E33), lineWidth: 1))
        .shadow(color: .black.opacity(0.28), radius: 16, y: 12)
    }
}

/// Where a photo from the camera button goes: pick a chat, and it opens with
/// the photo waiting above the text box.
struct SendToChatView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let onPick: (String) -> Void

    private var chats: [ConversationSummary] {
        model.conversations.filter { $0.active && !$0.leaving }
    }

    var body: some View {
        NavigationStack {
            List(chats, id: \.id) { conversation in
                Button {
                    onPick(conversation.id)
                    dismiss()
                } label: {
                    ConversationRow(conversation: conversation)
                }
                .buttonStyle(.plain)
            }
            .overlay {
                if chats.isEmpty {
                    ContentUnavailableView("No chats yet", systemImage: "bubble.left.and.bubble.right", description: Text("Start a chat first, then send it photos."))
                }
            }
            .navigationTitle("Send to")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
        .softEdge()
        #if os(macOS)
        .frame(width: 380, height: 420)
        #endif
    }
}

/// Keeps a form to a readable width in a wide pane. The margins go inside the
/// scroll view, so it still fills the pane and the toolbar's blur reaches
/// both edges.
struct ReadableWidth<Content: View>: View {
    @ViewBuilder var content: Content
    @State private var width: CGFloat = 0
    private let readable: CGFloat = 640

    var body: some View {
        content
            .contentMargins(.horizontal, max(0, (width - readable) / 2), for: .scrollContent)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}


/// Pinned chats as big coloured cards, each with the shape that says how
/// it's doing (live location, muted, unread, a group, or someone you love),
/// or the icon picked for it.
struct PinnedCards: View {
    let chats: [ConversationSummary]
    @Binding var confirm: ChatConfirm?
    @Binding var held: HeldChat?
    let open: (ConversationSummary) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(Array(chats.prefix(5).enumerated()), id: \.element.id) { i, chat in
                    PinnedCard(chat: chat, index: i)
                        .opensUnlessHeld(held) { open(chat) }
                        .chatActions(chat, confirm: $confirm, held: $held)
                        .accessibilityElement(children: .combine)
                        .accessibilityAddTraits(.isButton)
                        .accessibilityAction { open(chat) }
                }
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 4)
        }
    }
}

struct PinnedCard: View {
    @Environment(AppModel.self) private var model
    let chat: ConversationSummary
    let index: Int
    @State private var shown = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let colors: [UInt32] = [0xF4A6D0, 0x5DC584, 0xFFD23F, 0xC9BDFF, 0xFFB48A]

    private var sharing: SharedLocation? { model.sharedLocations.first { $0.conversationId == chat.id } }
    private var live: Bool { sharing != nil }

    /// "Live · 2.4 km away", or just that they're sharing when we don't know where we are.
    private var liveText: String {
        guard let person = sharing, let me = lastKnownLocation(model.location) else { return "Sharing live location" }
        return "Live · " + distanceAway(me.distance(from: CLLocation(latitude: person.latitude, longitude: person.longitude)))
    }

    private var cardColour: UInt32 { Self.colour(for: chat, model: model) }

    /// Its card's colour: what was picked for it, else the app's choice.
    static func colour(for chat: ConversationSummary, model: AppModel) -> UInt32 {
        chat.cardColour.flatMap(CardColour.init)?.rgb ?? automaticColour(for: chat, model: model)
    }

    /// With none picked: a group's colour; a person's ink, if they picked
    /// one; else steady from the chat's id.
    static func automaticColour(for chat: ConversationSummary, model: AppModel) -> UInt32 {
        if let colour = chat.groupColour { return colour.card }
        if chat.kind == .direct, let ink = Ink(named: model.profiles[chat.title]?.ink) { return ink.card }
        return colour(for: chat.id)
    }

    /// What's on its card: what was picked for it, else what says how it's doing.
    static func icon(for chat: ConversationSummary, model: AppModel) -> CardIcon {
        CardIcon(picked: chat.icon) ?? .drawing(shape(for: chat, model: model))
    }

    /// The shape that says how a pinned chat is doing.
    static func shape(for chat: ConversationSummary, model: AppModel) -> ShapeKind {
        if model.sharedLocations.contains(where: { $0.conversationId == chat.id }) { return .squiggle }
        if chat.mutedUntilMs != nil { return .moon }
        if chat.unread > 0 { return .bolt }
        if chat.kind == .group { return .clover }
        return .heart
    }

    /// The card's colour: steady for the chat, not its place in the row.
    /// FNV-1a over the id, as on Android.
    private static func colour(for id: String) -> UInt32 {
        var hash: UInt32 = 2_166_136_261
        for byte in id.utf8 {
            hash ^= UInt32(byte)
            hash = hash &* 16_777_619
        }
        return colors[Int(hash % UInt32(colors.count))]
    }
    private var muted: Bool { chat.mutedUntilMs != nil }
    private var unread: Bool { chat.unread > 0 }

    /// The moon says a chat is muted. With another icon, a small bell does.
    private var mutedMark: Text {
        muted && CardIcon(picked: chat.icon) != nil ? Text(Image(systemName: "bell.slash.fill")).font(.system(size: 11)) + Text(" ") : Text("")
    }

    private var preview: String {
        if chat.locked { return "Locked chat" }
        if let draft = chat.draftInList { return "Draft: \(draft)" }
        guard let text = chat.lastMessage else { return chat.active ? "No messages yet" : "This chat has ended" }
        if chat.kind == .group, let sender = chat.lastSender, !sender.isEmpty { return "\(model.name(sender)): \(text)" }
        return text
    }

    var body: some View {
        let bg = Color(rgb: cardColour)
        VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .topTrailing) {
                Avatar(chat: chat, size: 52, stamp: true)
                    .overlay(RoundedRectangle(cornerRadius: 17, style: .continuous).stroke(Palette.ink, lineWidth: 1.5))
                if unread {
                    Text(chat.unreadForUs > 0 ? "@ \(chat.unread)" : "\(chat.unread)")
                        .font(.system(size: 12.5, weight: .bold))
                        .accessibilityLabel(chat.unreadForUs > 0 ? "\(chat.unread) unread, \(chat.unreadForUs) for you" : "\(chat.unread) unread")
                        .foregroundStyle(.white)
                        .padding(.horizontal, 7)
                        .frame(minWidth: 24, minHeight: 24)
                        .background(Palette.ink, in: Capsule())
                        .overlay(Capsule().stroke(bg, lineWidth: 2.5))
                        .offset(x: 9, y: -9)
                        .transition(.scale)
                }
                if live {
                    PingDot()
                        .scaleEffect(2.2)
                        .offset(x: 6, y: 36)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Spacer(minLength: 6)
            VStack(alignment: .leading, spacing: 3) {
                Text(model.name(of: chat))
                    .font(.display(20))
                    .lineLimit(2)
                    .lineSpacing(-2)
                if live {
                    HStack(spacing: 5) {
                        Circle().fill(Color(rgb: 0x1F7A45)).frame(width: 7, height: 7)
                        Text(liveText).font(.system(size: 12.5, weight: .semibold))
                    }
                }
                (mutedMark + Text(shortTime(chat.lastActivityMs, today: model.today)).fontWeight(.semibold) + Text(" · " + preview))
                    .font(.system(size: 13.5))
                    .lineLimit(live ? 1 : 2)
                    .opacity(0.82)
            }
        }
        .foregroundStyle(Palette.ink)
        .padding(14)
        .frame(width: 172, height: 172, alignment: .topLeading)
        .background(alignment: .topTrailing) {
            let icon = Self.icon(for: chat, model: model)
            CardSticker(icon: icon, size: 58, delay: 0.15 + Double(index) * 0.08, phase: Double(index) * -0.7)
                .padding(10)
                .id(icon)
        }
        .background(bg, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .contentShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .scaleEffect(shown || reduceMotion ? 1 : 0.94)
        .opacity(shown || reduceMotion ? 1 : 0)
        .offset(y: shown || reduceMotion ? 0 : 6)
        .onAppear {
            withAnimation(.timingCurve(0.2, 0.8, 0.2, 1, duration: 0.34).delay(Double(index) * 0.06)) { shown = true }
        }
        .accessibilityLabel("\(model.name(of: chat))\(unread ? ", \(chat.unread) unread" : "")\(muted ? ", muted" : ""). \(preview)")
    }
}


private extension View {
    /// A list row with nothing of the list's own: no background, no line, no insets.
    func clearRow() -> some View {
        listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets())
    }
}

/// Whether all of a list is on screen (iOS 18 and macOS 15 on).
private struct AllFits: ViewModifier {
    @Binding var fits: Bool
    func body(content: Content) -> some View {
        if #available(iOS 18, macOS 15, *) {
            content.onScrollGeometryChange(for: Bool.self) { geo in
                geo.contentSize.height + geo.contentInsets.top + geo.contentInsets.bottom <= geo.containerSize.height
            } action: { _, now in
                fits = now
            }
        } else {
            content
        }
    }
}

/// Who can read what's here, under the chats. Opens `PrivacySheet`.
private struct PrivacyLine: View {
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 6) {
                Image(systemName: "lock.fill").font(.system(size: 11, weight: .semibold))
                Text("Only the people in a chat can read it")
                Image(systemName: "chevron.right").font(.system(size: 9, weight: .bold))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHint("Says how it works")
    }
}

/// Whether a list has scrolled well down (iOS 18 and macOS 15 on).
private struct ScrolledFar: ViewModifier {
    @Binding var far: Bool
    func body(content: Content) -> some View {
        if #available(iOS 18, macOS 15, *) {
            content.onScrollGeometryChange(for: Bool.self) { geo in
                geo.contentOffset.y + geo.contentInsets.top > 44
            } action: { _, now in
                far = now
            }
        } else {
            content
        }
    }
}

extension View {
    /// Opening a chat from its row: a click on the Mac (see `listSelection`),
    /// a link underneath elsewhere, so there's no chevron.
    func opensChat(_ id: String, open: @escaping () -> Void) -> some View {
        #if os(macOS)
        Button(action: open) { contentShape(Rectangle()) }
            .buttonStyle(.plain)
        #else
        background { NavigationLink(value: id) { EmptyView() }.opacity(0) }
        #endif
    }
}
