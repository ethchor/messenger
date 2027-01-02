import Foundation
import Observation
#if os(iOS)
import UIKit
#endif

/// How a message goes out, when there's more to it than sending.
struct SendWay {
    /// Nobody's device makes a sound for it.
    var silent = false
    /// Not now but at this time.
    var atMs: Int64?
    /// A reply in a thread that shows in the chat too.
    var alsoInChat = false

    func options(replyTo: String?, inThread: Bool) -> SendOptions {
        SendOptions(replyTo: replyTo, inThread: inThread, alsoInChat: inThread && alsoInChat, silent: silent, atMs: atMs)
    }
}

/// Somewhere to go: a chat, or something in it.
struct Place: Equatable {
    let conversationId: String
    /// The message its thread hangs off.
    var thread: String?
    /// To the chat's end, where its messages to send later are.
    var waiting = false
    /// To this message, in `thread` if that's set.
    var message: String?
    /// From a page that may be in a sheet, which has to go first.
    var fromPage = false

    /// More than the chat's name and its newest messages.
    var isInside: Bool { waiting || message != nil }
}

/// The message to bring into view in the open chat or thread. Each asking is
/// its own: the same one can be asked for again.
struct Focus: Equatable {
    let messageId: String
    let asked = UUID()
}

/// What the open chat shows when that isn't its latest messages: those around
/// one further up.
struct Around: Equatable {
    /// How many messages at a time, when looking back through a chat.
    static let step: UInt32 = 60

    let messageId: String
    var earlier = Around.step
    var later = Around.step
    var moreBefore = false
    var moreAfter = false
}

/// App state for the views. The Rust core owns the real state (keys, groups,
/// messages); this mirrors what's on screen and runs the sync loop.
@MainActor
@Observable
final class AppModel {
    enum Phase: Equatable {
        case starting
        case onboarding
        case recoveryKey(String)
        case ready
        case failed(String)
    }

    /// The simulator and the Mac app reach a server running on this Mac here.
    static let defaultServerURL = "https://qchat.qwantarc.com"
    private static let serverURLKey = "serverURL"
    private static let takesCallsKey = "serverTakesCalls"

    var phase: Phase = .starting
    var account: AccountInfo?
    var conversations: [ConversationSummary] = []
    var selectedConversationId: String? {
        didSet {
            if selectedConversationId != nil { showingExpenses = false }
            guard selectedConversationId != oldValue else { return }
            (focus, around) = (nil, nil)
        }
    }
    /// The message to bring into view in the open chat or thread.
    private(set) var focus: Focus?
    /// Set while the open chat shows what's around a message further up.
    private(set) var around: Around?
    @ObservationIgnored private var looking = false
    /// Goes up with each going somewhere: what's in the way makes room.
    private(set) var arrivals = 0
    /// A moment of the day it is: times from before that day are dates.
    private(set) var today = Date.now
    /// Your profile and settings, in the Mac window's detail pane in place of a chat.
    var showingSettings = false {
        didSet { if showingSettings { showingExpenses = false } }
    }
    /// The same place, with what everyone owes.
    var showingExpenses = false
    /// Goes up whenever a balance may be another: what shows one reads it again.
    private(set) var moneyTurns = 0
    /// A photo or video from the chats' camera button, waiting for its chat to open.
    var pendingCapture: PendingCapture?
    /// Messages of the open conversation (and recently opened ones), oldest first.
    var messages: [String: [MessageView]] = [:]
    /// The thread on screen, if any.
    var openThread: ThreadRef?
    /// Threads opened lately, by the id of the message they hang off: that
    /// message, then the replies, oldest first.
    var threads: [String: [MessageView]] = [:]
    var errorMessage: String?
    var isOnline = true
    var busy = false
    var serverURL: String
    /// Read receipts and typing indicators (kept by the core).
    var privacy = PrivacySettings(readReceipts: true, typingIndicators: true)
    /// Whether links show what they lead to, on this device (kept by the core).
    private(set) var linkPreviews = false
    /// Who is typing, by conversation id.
    var typing: [String: [String]] = [:]
    /// A recovery key that hasn't been confirmed as written down yet.
    var unconfirmedRecoveryKey: String?
    /// What the server offers. Nil until it has said so.
    private(set) var server: ServerInfo?
    /// The chat backup, as this device last knew.
    private(set) var backup: BackupStatus?
    /// The latest position of everyone sharing their location with us.
    var sharedLocations: [SharedLocation] = []
    /// The chats we share our own location in.
    var locationShares: [LocationShare] = []
    /// How everyone we know of appears, by username (ours too).
    var profiles: [String: PersonProfile] = [:]
    /// Profile photos on this device, by username.
    var profilePhotos: [String: String] = [:]
    /// The photos of our groups, by their id: where each is on this device.
    private(set) var groupPhotos: [String: String] = [:]
    @ObservationIgnored private var fetchingPhotos: Set<String> = []
    /// Whose photo isn't on this device yet, and whose is on its way.
    @ObservationIgnored private var photosToFetch: Set<String> = []
    @ObservationIgnored private var photosComing: Set<String> = []
    /// Some couldn't be had for want of a connection.
    @ObservationIgnored private var photosMissing = false
    /// A short confirmation at the foot of the screen, gone after 1.7 s.
    var toast: String?
    /// The messages that wait for their time, by chat: read with its messages.
    private(set) var waiting: [String: [LaterMessage]] = [:]
    /// The chat that's to go to its end, where those are.
    var endWanted: String?
    /// Somewhere in a locked chat, once whoever holds the device has shown
    /// it's them (see RootView).
    var lockedPlace: Place?
    /// A message to reply to, asked for from outside the chat (the viewer).
    var replyRequest: String?
    /// File › New Chat on the Mac: the chat list opens New chat.
    var composeRequest = 0
    @ObservationIgnored private var toastTask: Task<Void, Never>?
    /// Files on their way down.
    private(set) var fetching: Set<AttachmentRef> = []
    /// Where those are that came since the app opened, for a page with
    /// messages of its own.
    private(set) var fetched: [AttachmentRef: String] = [:]
    /// This device's position, while we share it anywhere.
    @ObservationIgnored let location = LocationService()
    /// Message notifications, and pushes that wake the app for them.
    @ObservationIgnored let notifications = MessageNotifications.shared

    @ObservationIgnored private var client: MessengerClient?
    @ObservationIgnored private var openedURL: String?
    @ObservationIgnored private var syncTask: Task<Void, Never>?
    @ObservationIgnored private var started = false
    /// False while the app is in the background or locked. Messages only
    /// count as read (and send read receipts) while someone could see them.
    @ObservationIgnored private var isVisible = true
    /// Where to go once the app is ready: a notification was tapped while
    /// starting.
    @ObservationIgnored private var pendingOpen: Place?
    /// Called once the account has left this device, to reset what the views keep.
    @ObservationIgnored var onSignedOut: (() -> Void)?
    /// Files waiting for one of the few fetches that run at once.
    @ObservationIgnored private var fetchQueue: [AttachmentRef] = []
    @ObservationIgnored private var fetchesRunning = 0
    /// What people do goes out one round at a time; asking during one asks
    /// for another.
    @ObservationIgnored private var sending = false
    @ObservationIgnored private var sendAgain = false
    @ObservationIgnored private var sendingPause: Task<Void, Never>?
    /// Goes up with every new network: a round from before may hang.
    @ObservationIgnored private var sendingOver = 0
    @ObservationIgnored private var network: NetworkWatch?
    @ObservationIgnored private let readChats = Rereading()
    @ObservationIgnored private let showing = Rereading()
    /// What came and isn't on screen yet.
    @ObservationIgnored private var news = News()
    @ObservationIgnored private let readReminders = Rereading()
    @ObservationIgnored private var readMessages: [String: Rereading] = [:]
    /// Drafts are kept one after the other: the last one typed counts.
    @ObservationIgnored private var keepingDrafts: Task<Void, Never>?
    /// Uploads go one round at a time; asking during one asks for another.
    @ObservationIgnored private var uploading = false
    @ObservationIgnored private var uploadAgain = false
    private let core: CoreQueue
    /// The call on this device, if any.
    @ObservationIgnored let calls: Calls

    init() {
        let core = CoreQueue()
        self.core = core
        calls = Calls(core: core)
        serverURL = UserDefaults.standard.string(forKey: Self.serverURLKey) ?? Self.defaultServerURL
        location.onFix = { [weak self] fix in self?.sendLocation(fix) }
        notifications.onOpen = { [weak self] place in self?.go(to: place) }
        notifications.onPush = { [weak self] in Task { await self?.syncNow() } }
        notifications.onCall = { [weak self] id, answer in Task { await self?.calls.respond(to: id, answer: answer) } }
        calls.onError = { [weak self] message in self?.errorMessage = message }
        calls.nameOfChat = { [weak self] id in self?.conversations.first { $0.id == id }?.title }
        network = NetworkWatch { [weak self] isOnline in self?.networkChanged(isOnline) }
        notifications.onReminderDone = { [weak self] id in await self?.reminderDone(id) }
        notifications.onRemindAgain = { [weak self] chat, id, at in await self?.remindAgain(id, in: chat, at: at) }
        notifications.onRemindersDropped = { [weak self] in Task { await self?.refreshReminders() } }
        notifications.onToken = { [weak self] token in self?.sendPushToken(token) }
        // iOS can launch the app in the background for a location update,
        // without any window: start here rather than from a view.
        Task { [weak self] in await self?.start() }
    }

    // MARK: - Startup and account

    func start() async {
        // Called at launch and again by the first window; runs once.
        guard phase == .starting, !started else { return }
        started = true
        AppFiles.removeTemporaryFiles()
        do {
            try await open(serverURL: serverURL)
            try await loadAccount()
        } catch {
            phase = .failed(error.userMessage)
        }
    }

    /// The splash's "Try again" after the core failed to open.
    func retryStart() async {
        guard case .failed = phase else { return }
        phase = .starting
        started = false
        await start()
    }

    /// Opens the core for the given server. The core keeps the server of a
    /// registered account, so this only matters before sign-up.
    private func open(serverURL: String) async throws {
        if client != nil, openedURL == serverURL { return }
        let directory = try AppFiles.dataDirectory().path
        // The database is encrypted with a key that never leaves the Keychain.
        let key = try DatabaseKey.load()
        client = nil
        client = try await core.run {
            let client = try MessengerClient(dataDir: directory, serverUrl: serverURL, dbKey: key)
            // The screen shows what was done at once; `sendNow` sends it.
            client.leaveSending(on: true)
            return client
        }
        openedURL = serverURL
    }

    private func requireClient() throws -> MessengerClient {
        guard let client else { throw AppError.notReady }
        return client
    }

    private func loadAccount() async throws {
        let client = try requireClient()
        let account = try await core.run { try client.account() }
        let pendingKey = try await core.run { try client.pendingRecoveryKey() }
        self.account = account
        guard let account else {
            phase = .onboarding
            return
        }
        serverURL = account.serverUrl
        if let pendingKey {
            phase = .recoveryKey(pendingKey)
        } else {
            enterApp()
        }
    }

    private func enterApp() {
        phase = .ready
        // As the server said last time: the call buttons don't wait for it.
        calls.offered = UserDefaults.standard.bool(forKey: Self.takesCallsKey)
        Task {
            await refreshProfiles()
            await refreshConversations()
            if let open = pendingOpen {
                pendingOpen = nil
                await arrive(at: open)
            }
            await refreshLocations()
            await loadSettings()
            await noteTimeZone()
            // Our photo goes up again before it could expire on the server.
            if let client = self.client { _ = try? await core.run { try client.refreshProfilePhoto() } }
            await setUpNotifications()
        }
        startSyncLoop()
        // Files that didn't finish going up last time.
        sendPendingMedia()
    }

    private func loadSettings() async {
        guard let client else { return }
        if let settings = try? await core.run({ try client.privacySettings() }) {
            privacy = settings
        }
        linkPreviews = (try? await core.run { try client.linkPreviews() }) ?? false
        unconfirmedRecoveryKey = try? await core.run { try client.pendingRecoveryKey() }
        await askServer()
    }

    /// What the server says of this app's versions.
    private var versions: AppVersions?
    private var closedUpdate = UserDefaults.standard.integer(forKey: AppModel.closedUpdateKey)
    private static let oldestKey = "update.oldest"
    private static let closedUpdateKey = "update.closed"

    /// Nothing, a card on the chats, or only the update.
    var update: AppUpdate {
        let kept = UInt32(clamping: UserDefaults.standard.integer(forKey: Self.oldestKey))
        let known = versions ?? AppVersions(latest: nil, oldest: kept > 0 ? kept : nil)
        return updateFor(versions: known, build: AppUpdates.build)
    }

    var showsUpdateCard: Bool { update == .available && closedUpdate < Int(versions?.latest ?? 0) }

    func closeUpdateCard() {
        closedUpdate = Int(versions?.latest ?? 0)
        UserDefaults.standard.set(closedUpdate, forKey: Self.closedUpdateKey)
    }

    /// What the server offers. Asked again after a sync until it has said so:
    /// the app may have started offline. And each time the app comes back:
    /// there may be a new version.
    @ObservationIgnored private var asksServer = true
    @ObservationIgnored private var asking: Task<Void, Never>?

    private func askServer() async {
        if asksServer, asking == nil {
            asking = Task {
                await readServer()
                if !Task.isCancelled { asking = nil }
            }
        }
        await asking?.value
    }

    private func readServer() async {
        guard let client, let info = try? await core.run({ try client.serverInfo() }), !Task.isCancelled else { return }
        asksServer = false
        server = info
        #if os(iOS)
        versions = info.iphone
        #else
        versions = info.mac
        #endif
        // An app that's too old stays so, also when it starts offline.
        UserDefaults.standard.set(Int(versions?.oldest ?? 0), forKey: Self.oldestKey)
        calls.offered = info.calls
        UserDefaults.standard.set(info.calls, forKey: Self.takesCallsKey)
    }

    /// It keeps chat backups.
    var hasBackups: Bool { server?.backups == true }

    /// It has terms and a privacy policy, as pages of its own.
    var hasTerms: Bool { server?.terms == true }

    /// The account that takes reports about people, if there is one.
    var reportsTo: String? { server?.reportsTo }

    /// Someone else takes reports about people.
    var canReport: Bool { reportsTo != nil && reportsTo != account?.username }

    private func normalizedServerURL() throws -> String {
        var url = serverURL.trimmingCharacters(in: .whitespacesAndNewlines)
        while url.hasSuffix("/") { url.removeLast() }
        guard url.hasPrefix("http://") || url.hasPrefix("https://"), URL(string: url) != nil else {
            throw MessengerError.InvalidInput(message: "The server address should look like https://chat.example.com")
        }
        serverURL = url
        UserDefaults.standard.set(url, forKey: Self.serverURLKey)
        return url
    }

    /// Signs up. `invite` is the code a server that lets people in by
    /// invitation asks for.
    func register(username: String, invite: String? = nil) async {
        await whileBusy {
            try await self.open(serverURL: self.normalizedServerURL())
            let client = try self.requireClient()
            let registration = try await self.core.run { try client.register(username: username, invite: invite) }
            self.account = registration.account
            self.phase = .recoveryKey(registration.recoveryKey)
        }
    }

    func recover(username: String, recoveryKey: String) async {
        await whileBusy {
            try await self.open(serverURL: self.normalizedServerURL())
            let client = try self.requireClient()
            self.account = try await self.core.run { try client.recover(username: username, recoveryKey: recoveryKey) }
            self.enterApp()
        }
    }

    func confirmRecoveryKeySaved() async {
        await whileBusy {
            let client = try self.requireClient()
            try await self.core.run { try client.confirmRecoveryKeySaved() }
            self.unconfirmedRecoveryKey = nil
            if self.phase != .ready {
                self.enterApp()
            }
        }
    }

    // MARK: - Account settings (these throw so the settings screen can show errors inline)

    /// A new invite code for someone to sign up with: it works once, for a week.
    func createInvite() async throws -> Invite {
        let client = try requireClient()
        return try await core.run { try client.createInvite() }
    }

    /// Whether this account's server asks new people for an invite code.
    func serverInviteOnly() async throws -> Bool {
        let client = try requireClient()
        return try await core.run { try client.serverInfo() }.inviteOnly
    }

    /// Replaces the recovery key. The old one stops working at once.
    func newRecoveryKey() async throws -> String {
        let client = try requireClient()
        let key = try await core.run { try client.newRecoveryKey() }
        unconfirmedRecoveryKey = key
        return key
    }

    // MARK: - The chat backup

    /// What there is to say about the backup, for the settings.
    func refreshBackup() async {
        guard let client, let status = try? await core.run({ try client.backupStatus() }) else { return }
        backup = status
    }

    /// Whether the server keeps backups, before the first sync says so.
    func askAboutBackups() async { await askServer() }

    /// At sign-up, when nothing has to be typed. It's in Settings if this
    /// doesn't work.
    func startBackups() {
        Task { try? await turnOnBackup(recoveryKey: nil) }
    }

    /// Needs the recovery key if this device doesn't have what comes from it.
    func turnOnBackup(recoveryKey: String?) async throws {
        try await changeBackup { try $0.turnOnBackup(recoveryKey: recoveryKey) }
    }

    /// Also deletes the backup on the server.
    func turnOffBackup() async throws {
        try await changeBackup { try $0.turnOffBackup() }
    }

    /// Makes one now, or tries again to bring the chats back.
    func backUpNow() async throws {
        try await changeBackup { try $0.backUpNow() }
    }

    private func changeBackup(_ change: @escaping @Sendable (MessengerClient) throws -> Void) async throws {
        let client = try requireClient()
        #if os(iOS)
        let background = BackgroundTime("Backing up chats")
        defer { background.end() }
        #endif
        do {
            try await core.run { try change(client) }
        } catch {
            await refreshBackup()
            throw error
        }
        await refreshBackup()
        // Chats may have come from the backup.
        await refreshConversations()
    }

    /// Leaves every chat, deletes the account on the server and erases this
    /// device, then goes back to sign-up.
    func deleteAccount() async throws {
        let client = try requireClient()
        await calls.leave()
        stopSyncLoop()
        do {
            try await core.run { try client.deleteAccount() }
        } catch {
            startSyncLoop()
            throw error
        }
        signedOut()
    }

    // MARK: - Linked devices

    /// This device's name, as other devices list it.
    static var deviceName: String {
        #if os(iOS)
        UIDevice.current.name
        #else
        Host.current().localizedName ?? "Mac"
        #endif
    }

    /// On a new device: the text for the QR code another device scans.
    func beginLink() async throws -> String {
        try await open(serverURL: normalizedServerURL())
        let client = try requireClient()
        let name = Self.deviceName
        return try await core.run { try client.beginLink(deviceName: name) }
    }

    /// On the new device: waits until the other device approves, then signs
    /// in. Returns when done or cancelled.
    func waitForLink() async {
        while !Task.isCancelled {
            do {
                let client = try requireClient()
                if try await core.run({ try client.finishLink() }) {
                    try await loadAccount()
                    return
                }
            } catch {
                errorMessage = error.userMessage
                return
            }
            try? await Task.sleep(for: .seconds(2))
        }
    }

    /// The name a device showing `code` gave itself. Throws if it isn't a link code.
    func linkRequestName(_ code: String) async throws -> String {
        let client = try requireClient()
        return try await core.run { try client.linkRequestName(code: code) }
    }

    func approveLink(_ code: String, withHistory: Bool) async throws {
        let client = try requireClient()
        try await core.run { try client.approveLink(code: code, withHistory: withHistory) }
        Task { await syncNow() }
    }

    func linkedDevices() async throws -> [LinkedDevice] {
        let client = try requireClient()
        return try await core.run { try client.devices() }
    }

    func removeDevice(_ deviceId: String) async throws {
        let client = try requireClient()
        try await core.run { try client.removeDevice(deviceId: deviceId) }
    }

    // MARK: - Claude on a computer

    func connectors() async throws -> [Connector] {
        let client = try requireClient()
        return try await core.run { try client.connectors() }
    }

    /// The chats that can be picked for it.
    func chatsForConnector() async throws -> [ConversationSummary] {
        let client = try requireClient()
        return try await core.run { try client.chatsForConnector() }
    }

    /// What the computer showing `code` is called. Throws if the code is no longer good.
    func connectorName(_ code: String) async throws -> String {
        let client = try requireClient()
        return try await core.run { try client.connectorRequest(code: code).name }
    }

    func approveConnector(_ code: String, _ choice: ConnectorChoice) async throws {
        let client = try requireClient()
        try await core.run {
            _ = try client.approveConnector(
                code: code, chats: Array(choice.chats), maySend: choice.maySend, withEarlier: choice.withEarlier)
        }
        Task { await syncNow() }
    }

    func setConnector(_ id: String, _ choice: ConnectorChoice) async throws {
        let client = try requireClient()
        try await core.run {
            try client.setConnector(
                id: id, chats: Array(choice.chats), maySend: choice.maySend, withEarlier: choice.withEarlier)
        }
        Task { await syncNow() }
    }

    func removeConnector(_ id: String) async throws {
        let client = try requireClient()
        try await core.run { try client.removeConnector(id: id) }
        Task { await syncNow() }
    }

    /// A new account key with the recovery key: every other device is signed
    /// out, and chats end until started again.
    func resetIdentity(recoveryKey: String) async throws {
        let client = try requireClient()
        stopSyncLoop()
        defer { startSyncLoop() }
        account = try await core.run { try client.resetIdentity(recoveryKey: recoveryKey) }
        await refreshConversations()
    }

    /// Leaves every chat and erases this device; the recovery key brings the
    /// account back.
    func removeFromDevice() async throws {
        let client = try requireClient()
        await calls.leave()
        stopSyncLoop()
        do {
            try await core.run { try client.removeFromDevice() }
        } catch {
            startSyncLoop()
            throw error
        }
        signedOut()
    }

    /// Panic wipe: erases this device at once, without the network. The
    /// recovery key brings the account back, without the old messages.
    func wipeThisDevice() async {
        guard let client else { return }
        stopSyncLoop()
        do {
            try await core.run { try client.wipeThisDevice() }
        } catch {
            errorMessage = error.userMessage
        }
        signedOut()
    }

    private func signedOut() {
        calls.forget()
        location.setSharing(false)
        notifications.forget()
        VoicePlayer.shared.stop()
        AppFiles.removeTemporaryFiles()
        fetchQueue = []
        fetching = []
        fetched = [:]
        photosToFetch = []
        sharedLocations = []
        locationShares = []
        account = nil
        conversations = []
        messages = [:]
        waiting = [:]
        openThread = nil
        threads = [:]
        typing = [:]
        endWanted = nil
        lockedPlace = nil
        selectedConversationId = nil
        EmojiCatalog.reset()
        unconfirmedRecoveryKey = nil
        // Whoever signs in next asks for themselves, perhaps another server.
        asking?.cancel()
        asking = nil
        asksServer = true
        server = nil
        backup = nil
        privacy = PrivacySettings(readReceipts: true, typingIndicators: true)
        profiles = [:]
        phase = .onboarding
        onSignedOut?()
    }

    func setPrivacy(_ settings: PrivacySettings) async {
        let previous = privacy
        privacy = settings
        if !settings.typingIndicators { typing = [:] }
        let ok = await perform { try $0.setPrivacySettings(settings: settings) }
        if !ok { privacy = previous }
    }

    func setLinkPreviews(_ on: Bool) async {
        linkPreviews = on
        let ok = await perform { try $0.setLinkPreviews(on: on) }
        if !ok { linkPreviews = !on }
        // The links on screen gain what they lead to, or lose it.
        for id in messages.keys { await loadMessages(id) }
    }

    /// Reads the page behind a link that's being written. The site sees this
    /// device, so only with previews on.
    func readLink(_ url: String) async -> LinkDraft? {
        guard linkPreviews, let client else { return nil }
        return try? await core.run { try client.readLink(url: url) }
    }

    /// Messages whose missing preview was looked for since the app started.
    @ObservationIgnored private var previewsSought: Set<String> = []
    @ObservationIgnored private var seekingPreview: Task<Void, Never>?

    /// Gets the preview of a message that came without one: whoever wrote it
    /// has them off. Only for well-known sites (the core sees to that), as
    /// another could be the sender's own and tell them when it's read.
    func fillPreview(of message: MessageView, in conversationId: String) {
        guard linkPreviews, let client, let preview = message.preview, !preview.fromPage, preview.site != .web,
              !message.vanish, previewsSought.insert(message.id).inserted else { return }
        let before = seekingPreview
        seekingPreview = Task {
            // One after the other: a chat can be full of links.
            await before?.value
            let id = message.id
            guard let draft = try? await core.run({ try client.readLinkOf(conversationId: conversationId, messageId: id) })
            else { return }
            let bars = draft.preview.site == .youTube
            let picture = await Task.detached(priority: .utility) {
                draft.picture.flatMap { MediaPreparation.linkPicture($0, withoutBars: bars)?.jpeg }
            }.value
            let found = NewPreview(url: draft.preview.url, title: draft.preview.title, description: draft.preview.description, picture: picture)
            guard (try? await core.run({ try client.keepPreview(conversationId: conversationId, messageId: id, preview: found) })) != nil
            else { return }
            await loadMessages(conversationId)
            if let ref = openThread, ref.conversationId == conversationId { await loadThread(ref) }
        }
    }

    /// The picture that came with a message's link.
    func previewPicture(of messageId: String, in conversationId: String) async -> Data? {
        guard let client else { return nil }
        return try? await core.run { try client.previewPicture(conversationId: conversationId, messageId: messageId) }
    }

    // MARK: - Before a link opens

    /// What to say about a link before it opens, and whether to ask at all.
    func checkLink(_ url: String) async -> LinkCheck? {
        do {
            let client = try requireClient()
            return try await core.run { try client.checkLink(url: url) }
        } catch {
            errorMessage = error.userMessage
            return nil
        }
    }

    /// Opens this link's site without asking from now on.
    func trustSite(_ url: String) async {
        _ = await perform { try $0.trustSite(url: url) }
    }

    func trustedSites() async -> [String] {
        guard let client else { return [] }
        return (try? await core.run { try client.trustedSites() }) ?? []
    }

    func askAboutAllSites() async {
        _ = await perform { try $0.askAboutAllSites() }
    }

    // MARK: - Sync

    /// The app is on screen. What fails while it isn't says nothing: iOS cuts
    /// its connections off when it puts it to sleep.
    @ObservationIgnored private var inFront = true
    /// A request got no answer: another try, a little later, decides whether
    /// there's no connection.
    @ObservationIgnored private var doubt: Task<Void, Never>?

    private func gotThrough() {
        doubt?.cancel()
        doubt = nil
        if !isOnline { isOnline = true }
    }

    private func gotNoAnswer() {
        guard inFront, isOnline, doubt == nil else { return }
        let patience = network?.isConnected == false ? 2.0 : 6.0
        doubt = Task {
            // Doesn't count the time the device sleeps.
            try? await Task.sleep(for: .seconds(patience), clock: .suspending)
            guard !Task.isCancelled, phase == .ready, let client else { return }
            do {
                let report = try await core.run { try client.sync(waitMs: 0) }
                // This task ends with the doubt; what came has to be shown.
                Task { await apply(report) }
                gotThrough()
            } catch {
                guard !Task.isCancelled else { return }
                doubt = nil
                guard error.isNetworkError else { return }
                isOnline = false
                // The round that's going may hang; one that doesn't wait says
                // sooner that we're back.
                stopSyncLoop()
                startSyncLoop()
            }
        }
    }

    /// The app left the screen.
    func wentAway() {
        inFront = false
        doubt?.cancel()
        doubt = nil
    }

    /// The app is on screen again. Connections from before it left are likely
    /// dead, and the loop may be in one, or in a long pause.
    func cameBack() {
        guard !inFront else { return }
        inFront = true
        guard phase == .ready, let client else { return }
        client.networkChanged()
        if network?.isConnected != false { isOnline = true }
        asksServer = true
        guard syncTask != nil else { return }
        stopSyncLoop()
        startSyncLoop()
        // Now, not once the round has waited for messages.
        Task { await askServer() }
    }

    /// Long-polls the server forever, refreshing what's on screen after each
    /// round. Backs off while offline.
    private func startSyncLoop() {
        guard syncTask == nil, let client else { return }
        syncTask = Task { [weak self] in
            var failures = 0
            await self?.calls.prepare(client)
            // What waited while the app was closed, or had no connection.
            self?.sendNow()
            while !Task.isCancelled {
                guard let core = self?.core else { return }
                // After trouble one that doesn't wait: it says we're back.
                let wait: UInt32 = failures == 0 && self?.isOnline == true ? 25_000 : 0
                do {
                    let report = try await core.poll { try client.sync(waitMs: wait) }
                    // Also when another round took over meanwhile: what this
                    // one brought, such as a call, no other says again.
                    guard let self else { return }
                    self.gotThrough()
                    failures = 0
                    // The next round doesn't wait for the screen: it's what
                    // gets ready for a call that rings.
                    Task {
                        await self.apply(report)
                        await self.askServer()
                    }
                } catch {
                    guard let self, !Task.isCancelled else { return }
                    if !error.isNetworkError {
                        self.errorMessage = error.userMessage
                    } else {
                        self.gotNoAnswer()
                    }
                    // Someone who's looking shouldn't wait long to be back.
                    let longest = self.inFront ? 8 : 30
                    try? await Task.sleep(for: .seconds(failures == 0 ? 0.3 : Double(min(1 << min(failures, 5), longest))))
                    failures += 1
                }
            }
        }
    }

    private func stopSyncLoop() {
        syncTask?.cancel()
        syncTask = nil
    }

    /// The connection went, came back or is another one. What's still open
    /// over the last one would only time out, and what waits can go now.
    private func networkChanged(_ isOnline: Bool) {
        guard phase == .ready, let client else { return }
        client.networkChanged()
        sendingOver += 1
        sending = false
        doubt?.cancel()
        doubt = nil
        guard isOnline else {
            // Often only for a moment, as when the phone wakes.
            gotNoAnswer()
            return
        }
        stopSyncLoop()
        startSyncLoop()
        sendNow()
    }

    /// Sends what was just done here, and word of what came. The core keeps
    /// it all and comes back at once, so the screen shows it already. Offline,
    /// this tries again for a while, and after that once a sync gets through.
    func sendNow() {
        guard let client else { return }
        sendAgain = true
        sendingPause?.cancel()
        guard !sending else { return }
        sending = true
        let over = sendingOver
        Task {
            #if os(iOS)
            // Long enough, usually, to finish if the app is sent away meanwhile.
            let background = BackgroundTime("Sending")
            defer { background.end() }
            #endif
            var failures = 0
            while sendAgain, over == sendingOver {
                sendAgain = false
                do {
                    if try await core.run({ try client.sendQueued() }) {
                        // There may be more, which doesn't wait for the screen.
                        sendAgain = true
                        Task { await showSent() }
                    }
                    failures = 0
                } catch {
                    // Anything else, the sync runs into as well, and says so.
                    guard error.isNetworkError, failures < 4, over == sendingOver else { continue }
                    let pause = Task { [failures] in _ = try? await Task.sleep(for: .seconds(1 << failures)) }
                    sendingPause = pause
                    await pause.value
                    failures += 1
                    sendAgain = true
                }
            }
            if over == sendingOver { sending = false }
        }
    }

    /// Messages that were on their way have arrived.
    private func showSent() async {
        if let id = selectedConversationId { await reload(id) }
        await refreshConversations()
    }

    /// One round now, without waiting (pull to refresh, back from background).
    /// Says whether it told of a call: that leaves the rest for the next one.
    @discardableResult
    func syncNow() async -> Bool {
        guard phase == .ready, let client else { return false }
        await calls.prepare(client)
        do {
            let report = try await core.run { try client.sync(waitMs: 0) }
            gotThrough()
            await apply(report)
            return !report.callsChanged.isEmpty
        } catch {
            if error.isNetworkError { gotNoAnswer() } else { errorMessage = error.userMessage }
            return false
        }
    }

    /// What syncs brought, for the screen.
    private struct News {
        var typing: Set<String> = []
        var chats: Set<String> = []
        var profiles = false
        var messages = false
        var files = false
    }

    /// Shows what a sync brought. If that takes longer than the next one,
    /// both go on screen together.
    private func apply(_ report: SyncReport) async {
        // A sync only takes in.
        sendNow()
        calls.changed(report.callsChanged)
        guard phase == .ready else { return }
        news.typing.formUnion(report.typingChanged)
        news.chats.formUnion(report.updatedConversations)
        news.profiles = news.profiles || report.profilesChanged
        news.messages = news.messages || report.newMessages > 0
        news.files = news.files || report.unsentMedia > 0 || report.backupDue
        await showing { [weak self] in await self?.showNews() }
    }

    private func showNews() async {
        let new = news
        news = News()
        if new.profiles || photosMissing { await refreshProfiles() }
        // First what someone is looking at.
        if let ref = openThread { await loadThread(ref) }
        if let id = selectedConversationId { await loadMessages(id) }
        for id in new.typing {
            await refreshTyping(id)
        }
        await refreshConversations()
        // Cheap, and it also notices shares that just ran out.
        await refreshLocations()
        // Drop cached messages of conversations that changed in the background.
        let elsewhere = new.chats.filter { $0 != selectedConversationId }
        for id in elsewhere {
            forgetMessages(of: id)
        }
        await showNotifications()
        await clearReadNotifications()
        await refreshReminders()
        if new.files {
            sendPendingMedia()
        }
        if new.messages {
            Task { await fetchNewMedia(in: elsewhere) }
        }
    }

    /// A chat that isn't open is read again once it is.
    private func forgetMessages(of conversationId: String) {
        messages[conversationId] = nil
        waiting[conversationId] = nil
    }

    func refreshConversations() async {
        await readChats { [weak self] in await self?.rereadConversations() }
    }

    private func rereadConversations() async {
        guard let client else { return }
        if let list = try? await core.run({ try client.conversations() }) {
            // Setting it draws everything again that shows a chat.
            if list != conversations { conversations = list }
            moneyTurns += 1
            notifications.setBadge(Self.badge(list))
            fetchGroupPhotos()
            // A chat open on screen that was merged into another with the same
            // person (both started one at once) carries on in that one.
            if let open = selectedConversationId, !list.contains(where: { $0.id == open }),
               let current = try? await core.run({ try client.currentConversationId(conversationId: open) }),
               current != open, list.contains(where: { $0.id == current }) {
                selectedConversationId = current
            }
        }
    }

    func loadMessages(_ conversationId: String) async {
        let read = readMessages[conversationId] ?? Rereading()
        readMessages[conversationId] = read
        await read { [weak self] in await self?.rereadMessages(conversationId) }
    }

    private func rereadMessages(_ conversationId: String) async {
        guard let client else { return }
        do {
            let asked = selectedConversationId == conversationId ? around : nil
            let (list, now) = try await readPage(client, conversationId)
            // After the page: one that goes out in between is in neither of
            // them for a moment, instead of in both.
            let later = await laterMessages(in: conversationId)
            if selectedConversationId == conversationId {
                // Gone elsewhere in it meanwhile: that's read next.
                guard around == asked else { return }
                if around != now { around = now }
            }
            if list != messages[conversationId] { messages[conversationId] = list }
            if let later, later != waiting[conversationId] ?? [] { waiting[conversationId] = later }
            fetchAutomatically(list, in: conversationId)
        } catch {
            errorMessage = error.userMessage
        }
    }

    /// A chat's latest messages, or those around the one that's looked for or at.
    private func readPage(_ client: MessengerClient, _ conversationId: String) async throws -> ([MessageView], Around?) {
        func read(_ asked: Around) async -> ([MessageView], Around?)? {
            let page = try? await core.run {
                try client.messagesAround(
                    conversationId: conversationId, messageId: asked.messageId, earlier: asked.earlier, later: asked.later)
            }
            guard let page else { return nil }
            var now = asked
            now.moreBefore = page.moreBefore
            now.moreAfter = page.moreAfter
            return (page.messages, now)
        }

        let isOpen = selectedConversationId == conversationId
        if isOpen, let around, let page = await read(around) { return page }
        let latest = try await core.run { try client.messages(conversationId: conversationId, limit: 500) }
        guard isOpen, openThread == nil, let focus, !latest.contains(where: { $0.id == focus.messageId }) else {
            return (latest, nil)
        }
        if let page = await read(Around(messageId: focus.messageId)) { return page }
        notHere(focus)
        return (latest, nil)
    }

    private func notHere(_ focus: Focus) {
        showToast("That message isn’t here any more")
        focused(focus)
    }

    /// The message is in view, or there's none to show.
    func focused(_ focus: Focus) {
        if self.focus == focus { self.focus = nil }
    }

    /// More of the open chat, before what's there of it or after. Returns
    /// whether there was any to get.
    @discardableResult
    func lookFurther(before: Bool) async -> Bool {
        guard let id = selectedConversationId, focus == nil, !looking, let now = around,
              before ? now.moreBefore : now.moreAfter
        else { return false }
        looking = true
        defer { looking = false }
        if before { around?.earlier += Around.step } else { around?.later += Around.step }
        await loadMessages(id)
        return true
    }

    /// Back to the end of the open chat, from further up.
    func showLatest() async {
        guard let id = selectedConversationId, around != nil else { return }
        leaveLookingBack(id)
        await loadMessages(id)
    }

    /// What's read next are the chat's latest messages: something of ours
    /// is about to be there.
    private func leaveLookingBack(_ conversationId: String) {
        if selectedConversationId == conversationId { (focus, around) = (nil, nil) }
    }

    func loadThread(_ ref: ThreadRef) async {
        let read = readMessages[ref.rootId] ?? Rereading()
        readMessages[ref.rootId] = read
        await read { [weak self] in await self?.rereadThread(ref) }
    }

    private func rereadThread(_ ref: ThreadRef) async {
        guard let client else { return }
        do {
            let list = try await core.run {
                try client.threadMessages(conversationId: ref.conversationId, messageId: ref.rootId, limit: 500)
            }
            if list != threads[ref.rootId] { threads[ref.rootId] = list }
            if openThread == ref, let focus, !list.contains(where: { $0.id == focus.messageId }) { notHere(focus) }
            fetchAutomatically(list, in: ref.conversationId)
        } catch {
            errorMessage = error.userMessage
        }
    }

    /// A message on screen, in a chat or an open thread.
    func message(_ id: String, in conversationId: String) -> MessageView? {
        if let message = messages[conversationId]?.first(where: { $0.id == id }) {
            return message
        }
        return threads.values.lazy.compactMap { $0.first { $0.id == id } }.first
    }

    /// The thread is on screen: its replies are read.
    func markThreadRead(_ ref: ThreadRef) async {
        guard isVisible, let client else { return }
        let unread = messages[ref.conversationId]?.first { $0.id == ref.rootId }?.thread?.unreadCount ?? 0
        _ = try? await core.run { try client.markThreadRead(conversationId: ref.conversationId, messageId: ref.rootId) }
        sendNow()
        if unread > 0 {
            // The "new" under the message goes, and so may the chat's count.
            await loadMessages(ref.conversationId)
            await refreshConversations()
        }
    }

    func refreshTyping(_ conversationId: String) async {
        guard let client else { return }
        let names = (try? await core.run { try client.typingUsers(conversationId: conversationId) }) ?? []
        if names != typing[conversationId] ?? [] { typing[conversationId] = names.isEmpty ? nil : names }
    }

    /// Tells the others we're typing (or stopped). The core throttles it.
    func setTyping(_ isTyping: Bool, in conversationId: String) {
        guard privacy.typingIndicators, let client else { return }
        Task { _ = try? await core.run { try client.setTyping(conversationId: conversationId, typing: isTyping) } }
    }

    /// Midnight went by, or it's another day where the device is now.
    func noteDay() {
        if !Calendar.current.isDateInToday(today) { today = .now }
    }

    /// The app came to the front and is unlocked, or went away or locked.
    func setVisible(_ visible: Bool) {
        let cameBack = visible && !isVisible
        isVisible = visible
        noteDay()
        guard cameBack, phase == .ready else { return }
        if let id = selectedConversationId {
            Task { await markRead(id) }
        }
        Task { await noteTimeZone() }
    }

    func markRead(_ conversationId: String) async {
        guard isVisible, let client else { return }
        notifications.clear(conversationId: conversationId)
        _ = try? await core.run { try client.markRead(conversationId: conversationId) }
        sendNow()
        // What's left to read: replies in threads that aren't open.
        await refreshConversations()
    }

    // MARK: - Profile

    func refreshProfiles() async {
        guard let client, let list = try? await core.run({ try client.profiles() }) else { return }
        photosMissing = false
        let now = Dictionary(list.map { ($0.username, $0) }, uniquingKeysWith: { _, last in last })
        // Whoever has a new one keeps the last until it's here.
        let photos = now.compactMapValues { $0.hasPhoto ? $0.photoPath ?? profilePhotos[$0.username] : nil }
        if now != profiles { profiles = now }
        if photos != profilePhotos { profilePhotos = photos }
        photosToFetch = Set(list.filter { $0.hasPhoto && $0.photoPath == nil }.map(\.username)).subtracting(photosComing)
        fetchProfilePhotos()
    }

    /// Fetches those that aren't here yet, a few at a time. Nothing waits for
    /// them.
    private func fetchProfilePhotos() {
        while photosComing.count < 3, let client, let name = photosToFetch.popFirst() {
            photosComing.insert(name)
            Task {
                do {
                    let path = try await core.run { try client.profilePhoto(username: name) }
                    if profilePhotos[name] != path { profilePhotos[name] = path }
                } catch {
                    if error.isNetworkError { photosMissing = true }
                }
                photosComing.remove(name)
                fetchProfilePhotos()
            }
        }
    }

    /// Fetches the photos of the groups that have one (the core keeps them),
    /// and forgets those that aren't any group's now.
    private func fetchGroupPhotos() {
        guard let client else { return }
        var wanted: [String: String] = [:]
        for chat in conversations {
            if case .photo(let id) = chat.picture { wanted[id] = chat.id }
        }
        for id in groupPhotos.keys where wanted[id] == nil { groupPhotos[id] = nil }
        for (id, chat) in wanted where groupPhotos[id] == nil && fetchingPhotos.insert(id).inserted {
            Task {
                if let path = try? await core.run({ try client.groupPhoto(conversationId: chat) }) {
                    groupPhotos[id] = path
                } else {
                    // Offline, most likely. Not again at once.
                    try? await Task.sleep(for: .seconds(30))
                }
                fetchingPhotos.remove(id)
            }
        }
    }

    /// Sets our profile photo from a square JPEG, or removes it (nil), and
    /// shares that with every chat. Returns whether it worked.
    @discardableResult
    func setProfilePhoto(_ jpeg: Data?) async -> Bool {
        var path: String?
        if let jpeg {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("profile-\(UUID().uuidString).jpg")
            guard (try? jpeg.write(to: url)) != nil else { return false }
            path = url.path
        }
        defer { if let path { try? FileManager.default.removeItem(atPath: path) } }
        let ok = await perform { try $0.setProfilePhoto(path: path) }
        if ok {
            if jpeg == nil, let me = account?.username { profilePhotos[me] = nil }
            await refreshProfiles()
        }
        return ok
    }

    /// Our avatar and ink, as others see them.
    var myProfile: PersonProfile? {
        account.flatMap { profiles[$0.username] }
    }

    /// Sets our avatar (nil: our initial) and ink, and shares them with every chat.
    func setProfile(avatar: AvatarDrawing?, ink: Ink) async {
        let avatarName = avatar?.rawValue ?? ""
        let inkName = ink.rawValue
        if await perform({ try $0.setProfile(avatar: avatarName, ink: inkName) }) {
            await refreshProfiles()
        }
    }

    /// Sets what we say about ourselves. Returns what's wrong with it, if
    /// anything is.
    func setAbout(name: String, pronouns: String, title: String) async -> String? {
        let wrong = await problem { try $0.setAbout(name: name, pronouns: pronouns, title: title) }
        await refreshProfiles()
        return wrong
    }

    /// Sets our status, or clears it (nil).
    func setStatus(_ status: PersonStatus?) async -> String? {
        let wrong = await problem { try $0.setStatus(status: status) }
        await refreshProfiles()
        return wrong
    }

    /// Shows others what time it is for us, or no longer.
    func showLocalTime(_ on: Bool) async {
        let zone = on ? Self.timeZone : nil
        await perform { try $0.shareTimeZone(zone: zone) }
        await refreshProfiles()
    }

    /// Where this device is now: if we show our time, the others hear when
    /// it has moved.
    func noteTimeZone() async {
        guard phase == .ready, let client else { return }
        let zone = Self.timeZone
        _ = try? await core.run { try client.noteTimeZone(zone: zone) }
        sendNow()
    }

    private static var timeZone: String {
        // Otherwise it stays what it was when the app started.
        NSTimeZone.resetSystemTimeZone()
        return TimeZone.current.identifier
    }

    // MARK: - Notifications

    /// Asks once to show notifications, and registers for pushes where the
    /// server and this build can (see `MessageNotifications`).
    func setUpNotifications() async {
        guard phase == .ready, notifications.enabled, let client else { return }
        // The system asks only after our own screen (NotificationPrompt).
        await notifications.refreshAuthorization()
        if notifications.authorization != .notDetermined || UserDefaults.standard.bool(forKey: "notifications.prompted") {
            await notifications.requestAuthorizationIfNeeded()
        }
        let info = try? await core.run { try client.pushInfo() }
        notifications.registerForPushes(serverCanPush: info?.apns ?? false)
    }

    func setNotificationsEnabled(_ on: Bool) async {
        if on { UserDefaults.standard.set(true, forKey: "notifications.prompted") }
        notifications.setEnabled(on)
        if on {
            await setUpNotifications()
        } else if let client {
            // The server forgets this device, and the chats stop waking it.
            _ = try? await core.run { try client.clearPushTarget() }
            sendNow()
        }
        await refreshReminders()
    }

    private func sendPushToken(_ token: Data) {
        guard let client else { return }
        // Builds run from Xcode use Apple's development push service.
        #if DEBUG
        let sandbox = true
        #else
        let sandbox = false
        #endif
        Task {
            do {
                try await core.run { try client.setPushTarget(target: .apns(token: token, sandbox: sandbox)) }
                sendNow()
                notifications.tokenSent(nil)
            } catch {
                notifications.tokenSent(error.userMessage)
            }
        }
    }

    /// New messages as notifications, unless they're on screen already.
    private func showNotifications() async {
        guard let client,
              let notes = try? await core.run({ try client.takeNotifications(limit: 50) }),
              !notes.isEmpty
        else { return }
        guard isVisible else {
            notifications.show(notes) { _ in false }
            return
        }
        #if os(macOS)
        // The window shows every chat, with its unread count.
        notifications.show(notes) { _ in true }
        #else
        // The open chat shows its messages, the open thread its replies, and
        // the list shows them all. A reply in a thread that isn't open still
        // gets a notification.
        let open = selectedConversationId
        let thread = openThread?.rootId
        notifications.show(notes) { note in
            open == nil || (note.conversationId == open && (note.threadRoot == nil || note.threadRoot == thread))
        }
        #endif
    }

    /// Takes down the notifications of messages read on another device, or
    /// deleted.
    private func clearReadNotifications() async {
        guard let client else { return }
        let shown = await notifications.shownMessages()
        guard !shown.isEmpty,
              let unread = try? await core.run({ try client.stillUnread(messageIds: shown) })
        else { return }
        notifications.clear(messageIds: shown.filter { !unread.contains($0) })
    }

    /// What's to be shown at a time of its own. Neither iOS nor macOS wakes
    /// the app for it, so the system has each ahead of time. Call it after a
    /// sync, and after changing what waits or what's saved.
    func refreshReminders() async {
        await readReminders { [weak self] in
            guard let self, let client = self.client, self.phase == .ready else { return }
            let (has, room) = await self.notifications.reminders()
            guard let changes = try? await self.core.run({ try client.remindersToShow(has: has, wakesUp: false, limit: UInt32(room)) })
            else { return }
            self.notifications.withdraw(reminders: changes.withdraw)
            for reminder in changes.show { await self.notifications.show(reminder) }
        }
    }

    /// Goes to a chat, or somewhere in it: a notification was tapped, say.
    func go(to place: Place) {
        guard phase == .ready else {
            pendingOpen = place
            return
        }
        Task {
            // The push may have brought a chat this screen hasn't seen yet.
            await refreshConversations()
            await arrive(at: place)
        }
    }

    private func arrive(at place: Place) async {
        guard let chat = conversations.first(where: { $0.id == place.conversationId }) else { return }
        // What a locked chat has inside stays there until it's unlocked.
        if place.isInside, chat.locked, selectedConversationId != chat.id {
            lockedPlace = place
        } else {
            await show(place)
        }
    }

    /// Opens a place, in a chat that isn't locked, or was unlocked for it.
    func show(_ place: Place) async {
        let id = place.conversationId
        var thread = place.thread
        if thread == nil, let message = place.message {
            // A reminder from a locked chat doesn't say that it's in a thread.
            let saved = await savedMessages(in: id)?.first { $0.message.id == message }?.message
            if let saved, !saved.alsoInChat { thread = saved.threadRoot }
        }
        arrivals += 1
        // A message that's in the open chat as it is: nothing to read for it.
        let isHere = selectedConversationId == id && place.message.map { message in
            messages[id]?.contains { $0.id == message } == true
        } == true
        if selectedConversationId != id { selectedConversationId = id }
        // What's open over the chat goes, unless it's what's asked for.
        let ref = thread.map { ThreadRef(conversationId: id, rootId: $0) }
        if openThread != ref { openThread = nil }
        #if os(iOS)
        // A sheet comes up only once the one before it has gone.
        if place.fromPage, ref != nil { try? await Task.sleep(for: .milliseconds(600)) }
        #endif
        guard selectedConversationId == id else { return }
        openThread = ref
        if let message = place.message { focus = Focus(messageId: message) }
        if let ref {
            await loadThread(ref)
        } else if place.message != nil {
            guard !isHere else { return }
            around = nil
            await loadMessages(id)
        } else {
            await showLatest()
            if place.waiting {
                // What's wrong with one of them may be new.
                await loadMessages(id)
                endWanted = id
            }
        }
    }

    #if os(iOS)
    /// iOS woke the app for a moment: fetch, so new messages get notifications.
    func backgroundRefresh() async {
        BackgroundRefresh.schedule()
        if UIApplication.shared.applicationState == .background { wentAway() }
        // Launched for this: give the core a moment to open.
        for _ in 0..<20 where phase == .starting {
            try? await Task.sleep(for: .milliseconds(250))
        }
        for _ in 0..<5 {
            guard await syncNow() else { break }
        }
        // iOS puts the app back to sleep after this. So whoever calls is in a
        // notification by then, and what there is to send gets one try here.
        await calls.refresh()
        while let client, (try? await core.run({ try client.sendQueued() })) == true {}
    }
    #endif

    // MARK: - Messages

    func send(_ text: String, to conversationId: String, replyTo: String?, preview: NewPreview? = nil, way: SendWay = SendWay()) async {
        let how = way.options(replyTo: replyTo, inThread: false)
        let sent = await perform { _ = try $0.sendText(conversationId: conversationId, text: text, options: how, preview: preview) }
        leaveLookingBack(conversationId)
        await loadMessages(conversationId)
        if sent { soundSent() }
        await refreshConversations()
    }

    /// What was left in the box of a chat, or of a thread in it.
    func draft(in conversationId: String, thread: String?) async -> Draft? {
        await keepingDrafts?.value
        guard let client else { return nil }
        return try? await core.run { try client.draft(conversationId: conversationId, thread: thread) }
    }

    func keepDraft(_ text: String, replyTo: String?, in conversationId: String, thread: String?) {
        guard let client else { return }
        let before = keepingDrafts
        keepingDrafts = Task {
            await before?.value
            _ = try? await core.run { try client.setDraft(conversationId: conversationId, thread: thread, text: text, replyTo: replyTo) }
            // The list says so.
            if thread == nil { await refreshConversations() }
        }
    }

    /// Puts a message aside until its time (`way` has it). Returns whether
    /// that worked: if not, its words belong back in the text box.
    func sendLater(
        _ text: String, to conversationId: String, replyTo: String?, inThread: Bool = false, preview: NewPreview?, way: SendWay
    ) async -> Bool {
        let how = way.options(replyTo: replyTo, inThread: inThread)
        let waits = await perform { _ = try $0.sendText(conversationId: conversationId, text: text, options: how, preview: preview) }
        if waits, !inThread { leaveLookingBack(conversationId) }
        await laterChanged(in: conversationId)
        return waits
    }

    /// Messages that fit what's looked for, in one chat or in all that aren't
    /// locked. Nil if that can't be read.
    func search(_ wish: SearchWish, in conversationId: String?, after: String?, limit: UInt32) async -> SearchPage? {
        guard let client else { return nil }
        return try? await core.run {
            try client.search(typed: wish.words, conversationId: conversationId, after: after, limit: limit, only: wish.only)
        }
    }

    /// The chat's messages with photos and videos, files or links, the latest
    /// first: those from before the message `before`.
    func shared(in conversationId: String, _ kind: SharedKind, before: String?) async -> SharedPage? {
        guard let client else { return nil }
        return try? await core.run { try client.shared(conversationId: conversationId, kind: kind, before: before, limit: 60) }
    }

    /// The messages we saved, in one chat or in all that aren't locked. Nil
    /// if that can't be read.
    func savedMessages(in conversationId: String?) async -> [SavedMessage]? {
        guard let client else { return nil }
        return try? await core.run { try client.savedMessages(conversationId: conversationId) }
    }

    /// When a message was sent, who has it and who read it. Nil if it's gone.
    func messageInfo(_ messageId: String, in conversationId: String) async -> MessageInfo? {
        guard let client else { return nil }
        return try? await core.run { try client.messageInfo(conversationId: conversationId, messageId: messageId) }
    }

    /// What the call a note in a chat is about was.
    func callInfo(_ callId: String) async -> CallInfo? {
        guard let client else { return nil }
        return try? await core.run { try client.callInfo(callId: callId) }
    }

    /// Saves a message for ourselves, with a reminder at a time or without one.
    func save(_ messageId: String, in conversationId: String, remindAt ms: Int64?) async {
        await changeSaved(ms.map { "Reminder set for \(dayAndTime($0, within: true))" } ?? "Saved") {
            try $0.saveMessage(conversationId: conversationId, messageId: messageId, remindAtMs: ms)
        }
    }

    func unsave(_ messageId: String) async {
        await changeSaved("Removed from saved messages") { try $0.unsaveMessage(messageId: messageId) }
    }

    /// Done with: these were ticked off in the list of what we saved.
    func tickOff(_ messageIds: Set<String>) async {
        #if os(iOS)
        // The list may go because the app does.
        let background = BackgroundTime("Ticking off saved messages")
        defer { background.end() }
        #endif
        await changeSaved(nil) { client in
            for id in messageIds { try client.unsaveMessage(messageId: id) }
        }
    }

    #if os(macOS)
    /// The same while the app quits, which waits for nothing.
    func tickOffAtOnce(_ messageIds: Set<String>) {
        for id in messageIds { try? client?.unsaveMessage(messageId: id) }
    }
    #endif

    private func changeSaved(_ done: String?, _ action: @escaping @Sendable (MessengerClient) throws -> Void) async {
        if await perform(action), let done { showToast(done) }
        await refreshReminders()
        // The message says that it's saved.
        if let id = selectedConversationId { await reload(id) }
    }

    /// "Done" on a reminder.
    private func reminderDone(_ messageId: String) async {
        guard await startedForAReminder() else { return }
        await unsave(messageId)
    }

    /// "Remind me in an hour", or tomorrow, on a reminder.
    private func remindAgain(_ messageId: String, in conversationId: String, at: Date) async {
        guard await startedForAReminder() else { return }
        // It may have been taken off the list on another device just now.
        if await savedMessages(in: conversationId)?.contains(where: { $0.message.id == messageId }) == true {
            await save(messageId, in: conversationId, remindAt: at.ms)
        } else {
            showToast("That message isn’t here any more")
        }
    }

    /// The app may have been started for what was done with a reminder, and
    /// goes back to sleep after.
    private func startedForAReminder() async -> Bool {
        for _ in 0..<20 where phase == .starting {
            try? await Task.sleep(for: .milliseconds(250))
        }
        return phase == .ready
    }

    /// The messages that wait for their time, in one chat or in all that
    /// aren't locked. Nil if that can't be read.
    func laterMessages(in conversationId: String?) async -> [LaterMessage]? {
        guard let client else { return nil }
        return try? await core.run { try client.laterMessages(conversationId: conversationId) }
    }

    /// Other words for a message that waits, or another time.
    func changeLater(_ message: LaterMessage, text: String? = nil, at ms: Int64? = nil) async {
        let id = message.id
        await perform { try $0.changeLater(messageId: id, text: text, atMs: ms) }
        await laterChanged(in: message.conversationId)
    }

    /// Doesn't wait any more. That's also our OK for one that can't go by itself.
    func sendLaterNow(_ message: LaterMessage) async {
        let id = message.id
        if await perform({ try $0.sendLaterNow(messageId: id) }) { soundSent() }
        await laterChanged(in: message.conversationId)
    }

    func cancelLater(_ message: LaterMessage) async {
        let id = message.id
        await perform { try $0.cancelLater(messageId: id) }
        await laterChanged(in: message.conversationId)
    }

    /// What waits in a chat is different now: the chat shows it, the other
    /// devices hear of it, and the system has something to show at its time.
    private func laterChanged(in conversationId: String) async {
        if selectedConversationId == conversationId { await reload(conversationId) } else { forgetMessages(of: conversationId) }
        await refreshReminders()
        await refreshConversations()
    }

    /// Not over a call, where the others would hear it too.
    private func soundSent() {
        if calls.ongoing == nil { SentSound.play() }
    }

    /// Whom a message in a group can mention, for picking after "@". In a
    /// thread, `@everyone` isn't offered.
    func mentionable(in conversationId: String, thread: Bool = false) async -> Mentionable {
        let others = ((try? await members(of: conversationId)) ?? []).filter { !$0.isMe }.map(\.username).sorted()
        let names = Dictionary(others.map { ($0, bareName($0)) }, uniquingKeysWith: { first, _ in first }).filter { $0.key != $0.value }
        return Mentionable(people: others, names: names, everyone: thread || others.isEmpty ? nil : others.count)
    }

    /// How many people `@everyone` in `text` notifies, when that's enough to
    /// ask first.
    func everyoneToAskAbout(_ text: String, in conversationId: String) async -> Int? {
        guard let client,
              let people = try? await core.run({ try client.everyoneToAskAbout(conversationId: conversationId, text: text) })
        else { return nil }
        return Int(people)
    }

    /// Replies in a thread; the reply shows there, and in the chat only if
    /// `way` says so. Returns whether it's there.
    func replyInThread(_ text: String, to ref: ThreadRef, preview: NewPreview? = nil, way: SendWay = SendWay()) async -> Bool {
        let how = way.options(replyTo: ref.rootId, inThread: true)
        let sent = await perform { _ = try $0.sendText(conversationId: ref.conversationId, text: text, options: how, preview: preview) }
        await loadThread(ref)
        if sent { soundSent() }
        await loadMessages(ref.conversationId)
        await refreshConversations()
        return sent
    }

    func react(to message: MessageView, in conversationId: String, emoji: String?) async {
        let messageId = message.id
        await perform { try $0.react(conversationId: conversationId, messageId: messageId, emoji: emoji) }
        await reload(conversationId)
    }

    func edit(_ message: MessageView, in conversationId: String, text: String) async {
        let messageId = message.id
        await perform { try $0.editMessage(conversationId: conversationId, messageId: messageId, text: text) }
        await reload(conversationId)
    }

    func delete(_ message: MessageView, in conversationId: String) async {
        let messageId = message.id
        await perform { try $0.deleteMessage(conversationId: conversationId, messageId: messageId) }
        await reload(conversationId)
        await refreshConversations()
    }

    /// Returns whether it's there.
    @discardableResult
    func sendPoll(_ poll: NewPoll, to conversationId: String, replyTo: String?, inThread: Bool = false, way: SendWay = SendWay()) async -> Bool {
        let how = way.options(replyTo: replyTo, inThread: inThread)
        let sent = await perform {
            _ = try $0.sendPoll(
                conversationId: conversationId,
                question: poll.question,
                answers: poll.filled,
                multiple: poll.multiple,
                options: how
            )
        }
        if !inThread { leaveLookingBack(conversationId) }
        await reload(conversationId)
        if sent { soundSent() }
        await refreshConversations()
        return sent
    }

    /// Votes in a poll, for the answers at these places. None takes our vote
    /// back.
    func vote(_ choices: [Int], on message: MessageView, in conversationId: String) async {
        let messageId = message.id
        await perform { try $0.vote(conversationId: conversationId, messageId: messageId, choices: choices.map(UInt32.init)) }
        await reload(conversationId)
    }

    func closePoll(_ message: MessageView, in conversationId: String) async {
        let messageId = message.id
        await perform { try $0.closePoll(conversationId: conversationId, messageId: messageId) }
        await reload(conversationId)
    }

    /// Does something about an expense. The chat shows it, then it goes.
    @discardableResult
    func changeMoney(in conversationId: String?, sound: Bool = false, _ action: @escaping @Sendable (MessengerClient) throws -> Void) async -> Bool {
        let went = await perform(action)
        if let conversationId {
            if sound { leaveLookingBack(conversationId) }
            await reload(conversationId)
        }
        if went, sound { soundSent() }
        await refreshConversations()
        return went
    }

    func expenses(in conversationId: String) async -> ExpenseList? {
        guard let client else { return nil }
        return try? await core.run { try client.expenses(conversationId: conversationId) }
    }

    func expenseHome() async -> ExpenseHome? {
        guard let client else { return nil }
        return try? await core.run { try client.expenseHome() }
    }

    func lastUpi() async -> String? {
        guard let client else { return nil }
        return (try? await core.run { try client.lastUpi() }) ?? nil
    }

    /// The chat, and first the thread that's open over it.
    private func reload(_ conversationId: String) async {
        if let ref = openThread, ref.conversationId == conversationId {
            await loadThread(ref)
        }
        await loadMessages(conversationId)
    }

    // MARK: - Files

    /// Sends prepared files, with `caption` as their text, maybe as a reply
    /// or (with `inThread`) in the thread under `replyTo`. The message shows
    /// at once; the files go up in the background. The core moves the files,
    /// and any it didn't take are deleted. Returns whether it's there.
    @discardableResult
    func sendMedia(
        _ attachments: [NewAttachment],
        caption: String,
        to conversationId: String,
        replyTo: String?,
        inThread: Bool = false,
        way: SendWay = SendWay()
    ) async -> Bool {
        let how = way.options(replyTo: replyTo, inThread: inThread)
        let sent = await perform {
            _ = try $0.sendMedia(
                conversationId: conversationId,
                caption: caption,
                attachments: attachments,
                options: how
            )
        }
        AppFiles.remove(attachments)
        if !inThread { leaveLookingBack(conversationId) }
        await reload(conversationId)
        if sent {
            soundSent()
            sendPendingMedia()
        }
        await refreshConversations()
        return sent
    }

    /// Uploads files waiting to go and sends their messages. Network errors
    /// leave them for the next sync; the server refusing a file fails its
    /// message, which then shows as not sent.
    func sendPendingMedia() {
        guard let client else { return }
        guard !uploading else {
            uploadAgain = true
            return
        }
        uploading = true
        Task {
            #if os(iOS)
            // Long enough, usually, to finish if the app is sent away meanwhile.
            let background = BackgroundTime("Sending files")
            defer { background.end() }
            #endif
            repeat {
                uploadAgain = false
                do {
                    try await core.run { try client.sendPending() }
                } catch {
                    if !error.isNetworkError { errorMessage = error.userMessage }
                }
                if let id = selectedConversationId { await reload(id) }
                await refreshConversations()
                await refreshBackup()
            } while uploadAgain
            uploading = false
        }
    }

    /// Fetches a file someone sent. `first` puts it ahead of those waiting:
    /// someone tapped it.
    func download(_ ref: AttachmentRef, first: Bool = false) {
        if fetching.contains(ref) {
            if first, let index = fetchQueue.firstIndex(of: ref) {
                fetchQueue.remove(at: index)
                fetchQueue.insert(ref, at: 0)
            }
            return
        }
        fetching.insert(ref)
        if first {
            fetchQueue.insert(ref, at: 0)
        } else {
            fetchQueue.append(ref)
        }
        runFetches()
    }

    /// A few at a time: each holds a thread while it waits on the network.
    private func runFetches() {
        while fetchesRunning < 3, !fetchQueue.isEmpty, let client {
            let ref = fetchQueue.removeFirst()
            fetchesRunning += 1
            Task {
                do {
                    let path = try await core.run {
                        try client.downloadAttachment(
                            conversationId: ref.conversationId,
                            messageId: ref.messageId,
                            position: ref.position
                        )
                    }
                    updateAttachment(ref) {
                        $0.state = .ready
                        $0.path = path
                    }
                    fetched[ref] = path
                } catch {
                    if case .InvalidInput(let message) = error as? MessengerError {
                        // Gone from the server, damaged, or the message went.
                        updateAttachment(ref) {
                            $0.state = .failed
                            $0.error = message
                        }
                    } else if error.isNetworkError {
                        gotNoAnswer()
                    }
                }
                fetching.remove(ref)
                fetchesRunning -= 1
                runFetches()
            }
        }
    }

    /// Photos and voice messages come down as soon as they're seen; videos
    /// and other files wait for a tap.
    private func fetchAutomatically(_ list: [MessageView], in conversationId: String) {
        for message in list where !message.deleted {
            for attachment in message.attachments
            where attachment.state == .remote && (attachment.kind == .photo || attachment.kind == .voice) {
                download(AttachmentRef(conversationId: conversationId, messageId: message.id, position: attachment.position))
            }
        }
    }

    /// New photos and voice messages in chats that aren't open, so they're
    /// there when the chat is.
    private func fetchNewMedia(in conversationIds: Set<String>) async {
        guard let client else { return }
        for id in conversationIds {
            if let recent = try? await core.run({ try client.messages(conversationId: id, limit: 30) }) {
                fetchAutomatically(recent, in: id)
            }
        }
    }

    /// Shows a file's new state where its message is on screen, without
    /// reading the whole chat again.
    private func updateAttachment(_ ref: AttachmentRef, _ change: (inout AttachmentView) -> Void) {
        func changed(_ list: [MessageView]) -> [MessageView]? {
            guard let m = list.firstIndex(where: { $0.id == ref.messageId }),
                  let a = list[m].attachments.firstIndex(where: { $0.position == ref.position })
            else { return nil }
            var list = list
            change(&list[m].attachments[a])
            return list
        }
        if let list = messages[ref.conversationId].flatMap(changed) {
            messages[ref.conversationId] = list
        }
        for (root, list) in threads {
            if let list = changed(list) { threads[root] = list }
        }
    }

    // MARK: - Conversations (these throw so sheets can show the error inline)

    func startDirectChat(with username: String) async throws {
        let client = try requireClient()
        let id = try await core.run { try client.startDirectChat(username: username) }
        sendNow()
        await refreshConversations()
        selectedConversationId = id
    }

    /// Starts a 1:1 chat again after this device fell behind in it, and
    /// opens the new one, which carries on from the old.
    func startOver(_ conversationId: String) async throws {
        let client = try requireClient()
        let id = try await core.run { try client.startOver(conversationId: conversationId) }
        sendNow()
        await refreshConversations()
        selectedConversationId = id
    }

    func createGroup(title: String, usernames: [String], look: GroupLook) async throws {
        let client = try requireClient()
        let (colour, picture) = (look.colour?.rawValue ?? "", NewGroupPicture(look.face))
        let id = try await core.run {
            try client.createGroup(title: title, usernames: usernames, colour: colour, picture: picture)
        }
        sendNow()
        await refreshConversations()
        selectedConversationId = id
    }

    /// Renames a group; everyone in it sees the new name.
    func renameGroup(_ conversationId: String, to title: String) async throws {
        let client = try requireClient()
        try await core.run { try client.renameGroup(conversationId: conversationId, title: title) }
        await refreshConversations()
        await loadMessages(conversationId)
    }

    /// Changes a group's colour, and its picture if there's a `newFace`;
    /// everyone in it sees them. Returns whether it's done: offline, it waits.
    func setLook(of group: ConversationSummary, to look: GroupLook, newFace: Bool) async throws -> Bool {
        let client = try requireClient()
        let picture = newFace ? NewGroupPicture(look.face) : .same
        let (id, colour) = (group.id, look.colour?.rawValue ?? "")
        try await core.run { try client.setGroupLook(conversationId: id, colour: colour, picture: picture) }
        await refreshConversations()
        await loadMessages(id)
        let now = conversations.first { $0.id == id }
        return now?.colour != group.colour || now?.picture != group.picture
    }

    /// Sends a copy of a message to up to five chats.
    func forward(_ messageId: String, from conversationId: String, to chats: [String]) async throws {
        let client = try requireClient()
        _ = try await core.run { try client.forwardMessage(conversationId: conversationId, messageId: messageId, to: chats) }
        soundSent()
        sendNow()
        await refreshConversations()
        for chat in chats { await loadMessages(chat) }
    }

    /// The safety number was compared: it stops showing as changed.
    func markSafetyChecked(_ conversationId: String) async {
        guard let client else { return }
        _ = try? await core.run { try client.markSafetyChecked(conversationId: conversationId) }
        await refreshConversations()
    }

    func addMembers(_ usernames: [String], to conversationId: String) async throws {
        let client = try requireClient()
        try await core.run { try client.addMembers(conversationId: conversationId, usernames: usernames) }
        await refreshConversations()
        await loadMessages(conversationId)
    }

    func removeMember(_ username: String, from conversationId: String) async throws {
        let client = try requireClient()
        try await core.run { try client.removeMember(conversationId: conversationId, username: username) }
        await refreshConversations()
        await loadMessages(conversationId)
    }

    /// Who's in a group, in one line: by name, then us. Nil for a chat with
    /// one person.
    func people(in conversationId: String) async -> String? {
        guard conversations.first(where: { $0.id == conversationId })?.kind == .group,
              let members = try? await members(of: conversationId) else { return nil }
        let names = members.filter { !$0.isMe }.map { name($0.username) }.sorted { $0.localizedStandardCompare($1) == .orderedAscending }
        // More than fit on a line anyway.
        return (names.prefix(20) + (members.contains(where: \.isMe) ? ["You"] : [])).joined(separator: ", ")
    }

    func members(of conversationId: String) async throws -> [MemberView] {
        let client = try requireClient()
        return try await core.run { try client.members(conversationId: conversationId) }
    }

    func safetyNumber(of conversationId: String) async throws -> SafetyNumber {
        let client = try requireClient()
        return try await core.run { try client.safetyNumber(conversationId: conversationId) }
    }

    /// The chat's state right now, to compare with everyone in it.
    func chatCheck(of conversationId: String) async throws -> ChatCheck {
        let client = try requireClient()
        return try await core.run { try client.chatCheck(conversationId: conversationId) }
    }

    /// Leaves a chat. The others see it once one of them is online; until
    /// then it shows as leaving.
    func leave(_ conversationId: String) async throws {
        let client = try requireClient()
        try await core.run { try client.leaveConversation(conversationId: conversationId) }
        sendNow()
        await refreshConversations()
        await loadMessages(conversationId)
    }

    // MARK: - Location sharing

    func refreshLocations() async {
        guard let client else { return }
        if let list = try? await core.run({ try client.sharedLocations() }), list != sharedLocations {
            sharedLocations = list
        }
        if let shares = try? await core.run({ try client.locationShares() }) {
            if shares != locationShares { locationShares = shares }
            location.setSharing(!shares.isEmpty)
        }
    }

    func locationShare(in conversationId: String) -> LocationShare? {
        locationShares.first { $0.conversationId == conversationId }
    }

    /// Starts sharing our location in a chat, until `until` (nil: until we stop).
    func startSharingLocation(in conversationId: String, until: Date?) async throws {
        let client = try requireClient()
        let untilMs = until.map { Int64($0.timeIntervalSince1970 * 1000) }
        try await core.run { try client.startSharingLocation(conversationId: conversationId, untilMs: untilMs) }
        sendNow()
        location.requestAccess()
        await refreshLocations()
        location.sendNow()
    }

    func stopSharingLocation(in conversationId: String) async throws {
        let client = try requireClient()
        try await core.run { try client.stopSharingLocation(conversationId: conversationId) }
        sendNow()
        await refreshLocations()
    }

    private func sendLocation(_ fix: LocationFix) {
        guard let client else { return }
        Task {
            _ = try? await core.run { try client.updateLocation(fix: fix) }
            sendNow()
        }
    }

    // MARK: - Helpers

    @discardableResult
    private func perform(_ action: @escaping @Sendable (MessengerClient) throws -> Void) async -> Bool {
        do {
            let client = try requireClient()
            try await core.run { try action(client) }
            // It's on its way while the screen is still to show it.
            sendNow()
            return true
        } catch {
            errorMessage = error.userMessage
            return false
        }
    }

    private func whileBusy(_ work: () async throws -> Void) async {
        busy = true
        defer { busy = false }
        do {
            try await work()
        } catch {
            errorMessage = error.userMessage
        }
    }
}

/// Splits "alice, bob carol" into usernames.
func parseUsernames(_ text: String) -> [String] {
    text.split(whereSeparator: { $0 == "," || $0.isWhitespace })
        .map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
        .filter { !$0.isEmpty }
}

// MARK: - What this device does with each chat

extension AppModel {
    /// The number on the app's icon: what each chat adds to it.
    static func badge(_ list: [ConversationSummary]) -> Int {
        list.reduce(0) { $0 + Int($1.badge) }
    }

    /// Runs one chat action, then shows the list as it is now.
    @discardableResult
    private func chatAction(_ action: @escaping @Sendable (MessengerClient) throws -> Void) async -> Bool {
        var ok = true
        do {
            let client = try requireClient()
            try await core.run { try action(client) }
            sendNow()
        } catch {
            errorMessage = error.userMessage
            ok = false
        }
        await refreshConversations()
        return ok
    }

    func showToast(_ text: String) {
        toastTask?.cancel()
        toast = text
        toastTask = Task {
            try? await Task.sleep(for: .milliseconds(1700))
            guard !Task.isCancelled else { return }
            toast = nil
        }
    }

    func setPinned(_ id: String, _ pinned: Bool) async {
        if pinned && conversations.filter({ $0.pinned && !$0.archived }).count >= 5 {
            showToast("Five pins is the max. Unpin one first")
            return
        }
        if await chatAction({ try $0.setPinned(conversationId: id, pinned: pinned) }) {
            showToast(pinned ? "Pinned to the top" : "Unpinned")
        }
    }

    /// Picks what's drawn on its card while it's pinned. Nil: the app picks.
    func setIcon(_ id: String, _ icon: String?) async {
        _ = await chatAction { try $0.setIcon(conversationId: id, icon: icon) }
    }

    /// Picks the colour of that card. Nil: the app picks.
    func setCardColour(_ id: String, _ colour: CardColour?) async {
        _ = await chatAction { try $0.setCardColour(conversationId: id, colour: colour?.rawValue) }
    }

    func setArchived(_ id: String, _ archived: Bool) async {
        if await chatAction({ try $0.setArchived(conversationId: id, archived: archived) }) {
            showToast(archived ? "Archived. It’s under the Archived filter" : "Back in your chats")
        }
    }

    /// Mutes for `duration` seconds, or for always with nil.
    func mute(_ id: String, for duration: TimeInterval?) async {
        let until: Int64 = duration.map { Int64((Date().timeIntervalSince1970 + $0) * 1000) } ?? mutedForever()
        if await chatAction({ try $0.muteConversation(conversationId: id, untilMs: until) }) {
            let label = switch duration {
            case nil: "Muted always"
            case 8 * 3600: "Muted for 8 hours"
            case 7 * 24 * 3600: "Muted for 1 week"
            default: "Muted"
            }
            showToast(label)
        }
    }

    func unmute(_ id: String) async {
        if await chatAction({ try $0.muteConversation(conversationId: id, untilMs: nil) }) {
            showToast("Unmuted")
        }
    }

    /// What a group notifies for, unless it's muted.
    func setLevel(_ id: String, _ level: NotificationLevel) async {
        if await chatAction({ try $0.setNotificationLevel(conversationId: id, level: level) }) {
            showToast(level == .all ? "Notifying you about all messages" : "Notifying you about mentions and replies")
        }
    }

    /// Words that count as a mention of us in a group.
    func keywords() async -> [String] {
        guard let client else { return [] }
        return (try? await core.run { try client.keywords() }) ?? []
    }

    /// Adds a keyword. Returns what's wrong with it, if anything is.
    func addKeyword(_ word: String) async -> String? {
        await problem { try $0.addKeyword(word: word) }
    }

    func removeKeyword(_ word: String) async -> String? {
        await problem { try $0.removeKeyword(word: word) }
    }

    /// Does something and returns what went wrong, for the screen it's on to say.
    private func problem(_ action: @escaping @Sendable (MessengerClient) throws -> Void) async -> String? {
        do {
            let client = try requireClient()
            try await core.run { try action(client) }
            sendNow()
            return nil
        } catch {
            return error.userMessage
        }
    }

    func setLocked(_ id: String, _ locked: Bool) async {
        await chatAction { try $0.setLocked(conversationId: id, locked: locked) }
    }

    func setRead(_ id: String, _ read: Bool) async {
        if read {
            if await chatAction({ try $0.markRead(conversationId: id) }) { showToast("Marked as read") }
            notifications.clear(conversationId: id)
        } else {
            if await chatAction({ try $0.markUnread(conversationId: id) }) { showToast("Marked as unread") }
        }
    }

    /// Everyone this account has blocked.
    func blockedUsers() async -> [String] {
        guard let client else { return [] }
        return (try? await core.run { try client.blockedUsers() }) ?? []
    }

    func setBlocked(_ username: String, _ blocked: Bool) async {
        if await chatAction({ try $0.setBlocked(username: username, blocked: blocked) }), blocked {
            showToast("Blocked")
        }
    }

    /// Reports someone to whoever looks after the server, and blocks them too
    /// if `block`. With `withMessage`, what they wrote goes along.
    func report(_ target: ReportTarget, reason: ReportReason, note: String, withMessage: Bool, block: Bool) async throws {
        let client = try requireClient()
        _ = try await core.run {
            _ = try client.report(
                username: target.username, reason: reason, note: note,
                conversationId: withMessage ? target.conversationId : nil, messageId: withMessage ? target.message?.id : nil
            )
            if block { try client.setBlocked(username: target.username, blocked: true) }
        }
        sendNow()
        await refreshConversations()
        showToast("Reported to @\(reportsTo ?? "")")
    }

    func clearChat(_ id: String) async {
        await chatAction { try $0.clearConversation(conversationId: id) }
        await loadMessages(id)
    }

    func deleteChat(_ id: String) async {
        if selectedConversationId == id { selectedConversationId = nil }
        await chatAction { try $0.deleteConversation(conversationId: id) }
        forgetMessages(of: id)
        notifications.clear(conversationId: id)
    }
}

// MARK: - Vanish mode

extension AppModel {
    func setVanishMode(_ id: String, _ on: Bool) async {
        do {
            let client = try requireClient()
            try await core.run { try client.setVanishMode(conversationId: id, on: on) }
            sendNow()
        } catch {
            errorMessage = error.userMessage
        }
        await loadMessages(id)
        await refreshConversations()
    }

    /// The chat left the screen: seen vanish-mode messages go.
    func closeChat(_ id: String) async {
        guard let client else { return }
        _ = try? await core.run { try client.closeConversation(conversationId: id) }
        await loadMessages(id)
        await refreshConversations()
    }

    /// The user took a screenshot with this chat open.
    func reportScreenshot(_ id: String) async {
        guard let client else { return }
        _ = try? await core.run { try client.reportScreenshot(conversationId: id) }
        sendNow()
        await loadMessages(id)
    }
}
