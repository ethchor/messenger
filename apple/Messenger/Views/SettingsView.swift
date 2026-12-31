import CoreImage.CIFilterBuiltins
import SwiftUI
#if os(iOS)
import UIKit
#endif

struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(Appearance.self) private var appearance
    @Environment(\.dismiss) private var dismiss
    @Environment(\.isPresented) private var isPresented

    @State private var newKey: String?
    @State private var confirmNewKey = false
    @State private var confirmRemove = false
    @State private var showDelete = false
    @State private var showReset = false
    @State private var working = false
    @State private var error: String?
    @State private var searching = false
    @State private var query = ""

    var body: some View {
        Group {
            if let account = model.account, model.phase == .ready {
                if searching {
                    SettingsResults(query: query, lock: lock.methodName, terms: model.hasTerms, backups: model.hasBackups, ask: ask) { page($0, account) }
                        #if os(iOS)
                        .contentMargins(.bottom, 90, for: .scrollContent)
                        #endif
                } else {
                    form(account)
                }
            } else {
                ContentUnavailableView("No account on this device", systemImage: "person.crop.circle.badge.questionmark")
            }
        }
        .navigationTitle("You")
        #if os(iOS)
        // The design's title: "You", large, in the display face.
        .pageHeader {
            HStack(spacing: 12) {
                if searching {
                    SearchBar(prompt: "Search settings", query: $query) {
                        withAnimation(.easeOut(duration: 0.2)) { searching = false; query = "" }
                    }
                } else {
                    Text("You")
                        .font(.display(30))
                        .displayTracking(30)
                        .foregroundStyle(Palette.text)
                        .accessibilityAddTraits(.isHeader)
                    Spacer()
                    RoundButton(systemImage: "magnifyingglass", label: "Search settings") {
                        withAnimation(.easeOut(duration: 0.2)) { searching = true }
                    }
                    // In a sheet; as the You tab there's nothing to close.
                    if isPresented {
                        Button("Done") { dismiss() }
                            .font(.system(size: 16, weight: .semibold))
                            .foregroundStyle(Palette.text)
                    }
                }
            }
            .padding(.leading, searching ? 16 : 20)
            .padding(.trailing, 16)
            .padding(.top, 8)
        }
        .toolbar(.hidden, for: .navigationBar)
        #else
        .searchable(text: $query, isPresented: $searching, prompt: "Search settings")
        #endif
        .confirmationDialog("Remove your account from this device?", isPresented: $confirmRemove, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { Task { await removeFromDevice() } }
        } message: {
            Text("You'll leave all your chats on this device. To sign in again you need your recovery key. Only messages in your chat backup come back.")
        }
        .sheet(item: newKeyItem) { item in
            NavigationStack {
                RecoveryKeyView(recoveryKey: item.key, isReplacement: true) {
                    newKey = nil
                }
            }
            #if os(macOS)
            .frame(minWidth: 520, minHeight: 560)
            #endif
        }
        .sheet(isPresented: $showDelete) {
            DeleteAccountView { lock.reset() }
        }
        .sheet(isPresented: $showReset) {
            ResetIdentityView()
        }
    }

    private func form(_ account: AccountInfo) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                MeCard(username: account.username, online: model.isOnline) {
                    profilePage
                }
                KitCard(radius: 24) {
                    HomeRow(title: "Saved messages", hint: "What you kept, and reminders",
                            systemImage: "bookmark.fill", tint: Palette.tileYellow) { savedPage }
                    HomeRow(title: "Messages to send later", hint: "What waits for its time", value: waitingCount,
                            systemImage: "clock.fill", tint: Palette.tilePeach) { laterPage }
                    HomeRow(title: "Expenses", hint: "Who owes whom",
                            systemImage: "indianrupeesign.circle.fill", tint: Palette.tileMint, last: true) { ExpensesHome(back: "You") }
                }
                KitLabel("Settings").padding(.horizontal, 2)
                KitCard(radius: 24) {
                    HomeRow(title: "Chats and appearance", hint: "Theme, ink, paper", value: appearance.ink.name,
                            systemImage: "paintpalette.fill", tint: Palette.tileYellow) { lookPage }
                    HomeRow(title: "Notifications", hint: notificationsHint, systemImage: "bell.fill", tint: Palette.tilePeach) {
                        DesignPage("Notifications") { NotificationsSection() }
                    }
                    HomeRow(title: "Privacy", hint: "Read receipts, typing, links", systemImage: "eye.fill", tint: Palette.tileLavender) {
                        privacyPage
                    }
                    HomeRow(title: "Security", hint: "App lock, panic wipe", value: lock.enabled ? lock.methodName : "Off",
                            systemImage: "checkmark.shield.fill", tint: Palette.tileMint) { securityPage }
                    HomeRow(title: "Linked devices", hint: "Your phone, Mac, and Claude", systemImage: "laptopcomputer.and.iphone",
                            tint: Palette.tileApricot) { LinkedDevicesView() }
                    HomeRow(title: "Account", hint: "Username, recovery key, chat backup", systemImage: "key.fill", tint: Palette.tileSky, last: true) {
                        accountPage(account)
                    }
                }
                KitLabel("Account").padding(.horizontal, 2)
                KitCard(radius: 24) {
                    NavigationLink { RecoveryKeyPage() } label: {
                        HStack(spacing: 12) {
                            Text("Recovery key").font(.system(size: 16)).frame(maxWidth: .infinity, alignment: .leading)
                            recoveryPill
                        }
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 16)
                        .frame(height: 56)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    backupRow
                    KitSeparator()
                    KitValue("Server", value: URL(string: account.serverUrl)?.host() ?? account.serverUrl)
                    KitSeparator()
                    KitLink(label: "Invite someone", hint: "A code to sign up with") { InvitePage() }
                    KitSeparator()
                    KitLink(label: "Safety numbers", value: safetyCount) { SafetyNumbersView() }
                }
                if model.hasTerms {
                    KitCard(radius: 24) {
                        pageRow("Privacy policy", .privacyPolicy)
                        KitSeparator()
                        pageRow("Terms", .terms)
                    }
                }
                KitCard(radius: 24) {
                    KitButton(label: "Remove from this device", weight: .medium, centred: true, height: 56) { confirmRemove = true }
                    KitSeparator()
                    KitButton(label: "Delete account", color: Palette.danger, weight: .semibold, centred: true, height: 56) { showDelete = true }
                }
                .disabled(working)
                if working {
                    ProgressView().frame(maxWidth: .infinity)
                }
                if let error {
                    Text(error).foregroundStyle(Palette.danger).font(.footnote).frame(maxWidth: .infinity)
                }
                Text("Qchat \(appVersion) · MLS encryption with a post-quantum key exchange")
                    .font(.system(size: 12.5))
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 20)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 24)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .background { HomeGround().ignoresSafeArea() }
        #if os(iOS)
        .contentMargins(.bottom, 90, for: .scrollContent)
        #endif
        .confirmationDialog("Create a new recovery key?", isPresented: $confirmNewKey, titleVisibility: .visible) {
            Button("Create new key") { Task { await createNewKey() } }
        } message: {
            Text("Your current key stops working the moment you make a new one.")
        }
    }

    // MARK: - Finding a setting

    @ViewBuilder
    private func page(_ place: SettingsPlace, _ account: AccountInfo) -> some View {
        switch place {
        case .profile: profilePage
        case .status: StatusPage()
        case .look: lookPage
        case .notifications: DesignPage("Notifications") { NotificationsSection() }
        case .keywords: KeywordsView()
        case .privacy: privacyPage
        case .blocked: BlockedView()
        case .security: securityPage
        case .safetyNumbers: SafetyNumbersView()
        case .devices: LinkedDevicesView()
        case .account: accountPage(account)
        case .recoveryKey: RecoveryKeyPage()
        case .backup: ChatBackupPage()
        case .invite: InvitePage()
        case .saved: savedPage
        case .later: laterPage
        case .expenses: ExpensesHome(back: "You")
        // Not pages: they're asked about, or in the browser (see `ask`).
        case .resetIdentity, .remove, .delete, .privacyPolicy, .terms: EmptyView()
        }
    }

    /// One of the server's own pages, which open in the browser.
    private func pageRow(_ label: String, _ place: SettingsPlace) -> some View {
        Button { ask(place) } label: {
            KitValue(label: label) {
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(.isLink)
    }

    private func ask(_ place: SettingsPlace) {
        switch place {
        case .resetIdentity: showReset = true
        case .remove: confirmRemove = true
        case .delete: showDelete = true
        case .privacyPolicy: ServerPage.privacy.open(on: model.serverURL)
        case .terms: ServerPage.terms.open(on: model.serverURL)
        default: break
        }
    }

    private var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? coreVersion()
    }

    private var notificationsHint: String {
        let n = model.notifications
        guard n.enabled else { return "Off" }
        return n.previews ? "Names and messages shown" : "Nothing readable on the lock screen"
    }

    private var safetyCount: String {
        let n = model.conversations.filter { $0.kind == .direct && $0.active }.count
        return n == 1 ? "1 chat" : "\(n) chats"
    }

    /// Under the recovery key, if the server keeps backups.
    @ViewBuilder private var backupRow: some View {
        if model.hasBackups {
            KitSeparator()
            NavigationLink { ChatBackupPage() } label: {
                HStack(spacing: 12) {
                    Text("Chat backup").font(.system(size: 16)).frame(maxWidth: .infinity, alignment: .leading)
                    if let (text, fine) = backupPill(model.backup) {
                        if fine { KitPill(text: text) } else { KitPill(text: text, dot: Color(rgb: 0xE5484D)) }
                    }
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.secondary)
                }
                .foregroundStyle(Palette.text)
                .padding(.horizontal, 14)
                .frame(minHeight: 54)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .task { await model.refreshBackup() }
        }
    }

    @ViewBuilder private var recoveryPill: some View {
        if model.unconfirmedRecoveryKey != nil {
            KitPill(text: "Not written down", dot: Color(rgb: 0xE5484D))
        } else {
            KitPill(text: "Written down")
        }
    }

    /// How many wait, but not that a locked chat has some.
    private var waitingCount: String {
        let n = model.conversations.reduce(0) { $0 + ($1.locked ? 0 : Int($1.later)) }
        return n > 0 ? "\(n)" : ""
    }

    private var savedPage: some View {
        DesignPage("Saved messages") { SavedList() }
    }

    private var laterPage: some View {
        DesignPage("Messages to send later") { LaterList() }
    }

    private var profilePage: some View {
        DesignPage("Profile") { ProfilePage() }
    }

    private var lookPage: some View {
        DesignPage("Chats and appearance") { LookPage() }
    }

    private var privacyPage: some View {
        DesignPage("Privacy") {
            KitCard {
                KitToggle("Read receipts", isOn: privacyBinding(\.readReceipts))
                KitSeparator()
                KitToggle("Typing indicators", isOn: privacyBinding(\.typingIndicators))
            }
            KitFoot("Read receipts say when a message reached you and when you read it. These go both ways: turn one off and you won’t see it from others either.")
            KitCard {
                KitToggle("Link previews", isOn: Binding(get: { model.linkPreviews }, set: { on in Task { await model.setLinkPreviews(on) } }))
            }
            .padding(.top, 8)
            KitFoot("Shows what links lead to: a title, a few words and a picture. When you write a link, this device gets them from the site, so the site sees your internet address, even before you send. They go along encrypted. If a link you’re sent came without one, this device asks the site too, but only well-known ones like YouTube. Any other could be the sender’s, so it isn’t contacted until you open the link.")
            TrustedSites()
            KitCard {
                KitLink(label: "Blocked", hint: "People who can't message you") { BlockedView() }
            }
            .padding(.top, 8)
        }
    }

    private var securityPage: some View {
        DesignPage("Security") {
            KitCard {
                KitToggle("Lock with \(lock.methodName)", hint: !lock.isAvailable && !lock.enabled ? "Set a passcode on this device first" : nil, isOn: lockBinding)
                    .disabled(!lock.isAvailable && !lock.enabled)
                if lock.enabled {
                    KitSeparator()
                    HStack {
                        Text("Lock after").font(.system(size: 16))
                        Spacer()
                        Picker("Lock after", selection: timeoutBinding) {
                            ForEach(AppLock.Timeout.allCases) { timeout in
                                Text(timeout.label).tag(timeout)
                            }
                        }
                        .labelsHidden()
                        .tint(Palette.secondary)
                    }
                    .padding(.horizontal, 14)
                    .frame(minHeight: 54)
                }
                KitSeparator()
                #if os(iOS)
                KitToggle("Hide in app switcher", isOn: Binding(get: { lock.hideContent }, set: { lock.setHideContent($0) }))
                #else
                KitToggle("Block screenshots and screen sharing", isOn: Binding(get: { lock.blockScreenCapture }, set: { lock.setBlockScreenCapture($0) }))
                #endif
            }
            KitCard {
                KitToggle("Panic wipe", hint: panicWipeShort, isOn: Binding(get: { lock.panicWipe }, set: { lock.setPanicWipe($0) }))
            }
            .padding(.top, 8)
            KitFoot("No confirmation, no network, nothing sent. Your recovery key brings the account back, and the chats that are in your chat backup.")
            KitCard {
                KitLink(label: "Safety numbers", value: safetyCount) { SafetyNumbersView() }
            }
            KitFoot("Compare a safety number with a friend in person to be sure nobody is in the middle of your chat.")
        }
    }

    private func accountPage(_ account: AccountInfo) -> some View {
        DesignPage("Account") {
            KitCard {
                KitValue("Username", value: "@\(account.username)", hint: "Yours for good. Deleting the account frees it")
                KitSeparator()
                NavigationLink { RecoveryKeyPage() } label: {
                    HStack(spacing: 12) {
                        Text("Recovery key").font(.system(size: 16)).frame(maxWidth: .infinity, alignment: .leading)
                        recoveryPill
                        Image(systemName: "chevron.right")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(Palette.secondary)
                    }
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 54)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                backupRow
                KitSeparator()
                KitValue("Server", value: URL(string: account.serverUrl)?.host() ?? account.serverUrl)
                KitSeparator()
                KitValue(label: "Account ID") {
                    Text(account.accountId).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                }
            }
            KitCard {
                KitButton(label: "Reset identity", color: Palette.danger, weight: .semibold, centred: true) { showReset = true }
            }
            .padding(.top, 8)
            KitFoot("Only for a stolen device. Your contacts will see a new safety number afterwards.")
        }
    }

    private var panicWipeShort: String {
        #if os(macOS)
        return "Press ⌥⇧⌘⌫ to erase this Mac instantly"
        #else
        return "Triple-tap “Chats” to erase this phone instantly"
        #endif
    }

    private var panicWipeHint: String {
        #if os(macOS)
        return "Panic wipe: press ⌥⇧⌘⌫ to erase everything on this Mac at once. There's no confirmation and nothing is sent; your recovery key brings the account back, and the chats that are in your chat backup."
        #else
        return "Panic wipe: triple-tap “Chats” to erase everything on this device at once. There's no confirmation and nothing is sent; your recovery key brings the account back, and the chats that are in your chat backup."
        #endif
    }

    // MARK: - Bindings

    private func privacyBinding(_ keyPath: WritableKeyPath<PrivacySettings, Bool>) -> Binding<Bool> {
        Binding(
            get: { model.privacy[keyPath: keyPath] },
            set: { value in
                var changed = model.privacy
                changed[keyPath: keyPath] = value
                let settings = changed
                Task { await model.setPrivacy(settings) }
            }
        )
    }

    private var lockBinding: Binding<Bool> {
        Binding(get: { lock.enabled }, set: { on in Task { await lock.setEnabled(on) } })
    }

    private var timeoutBinding: Binding<AppLock.Timeout> {
        Binding(get: { lock.timeout }, set: { lock.setTimeout($0) })
    }

    private var newKeyItem: Binding<KeyItem?> {
        Binding(get: { newKey.map(KeyItem.init) }, set: { if $0 == nil { newKey = nil } })
    }

    // MARK: - Actions

    private func createNewKey() async {
        working = true
        defer { working = false }
        do {
            newKey = try await model.newRecoveryKey()
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }

    private func removeFromDevice() async {
        working = true
        defer { working = false }
        do {
            try await model.removeFromDevice()
            lock.reset()
            dismiss()
        } catch {
            self.error = error.userMessage
        }
    }
}

/// Notifications: on or off, how they reach this device, and what they show.
private struct NotificationsSection: View {
    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(\.openURL) private var openURL

    private var notifications: MessageNotifications { model.notifications }

    var body: some View {
        KitCard {
            KitToggle("Notifications", isOn: Binding(
                get: { notifications.enabled },
                set: { on in Task { await model.setNotificationsEnabled(on) } }
            ))
            if notifications.enabled {
                KitSeparator()
                KitToggle("Show names and messages", isOn: Binding(
                    get: { notifications.previews },
                    set: { notifications.setPreviews($0) }
                ))
                if notifications.authorization == .denied {
                    KitSeparator()
                    KitValue(label: "Turned off in \(systemSettingsName)") {
                        Button("Open") { openSystemSettings() }
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(Palette.text)
                            .buttonStyle(.plain)
                    }
                }
            }
        }
        .task { await notifications.refreshAuthorization() }
        KitFoot("App lock doesn’t cover notifications. Hide names and messages to keep your chats behind the lock.")
        KitCard {
            KitLink(label: "Keywords", hint: "Words that count as a mention of you in a group") { KeywordsView() }
        }
        .padding(.vertical, 4)
        if notifications.enabled {
            KitCard {
                delivery
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .frame(minHeight: 54, alignment: .leading)
            }
            .padding(.top, 8)
        }
        KitFoot("A push carries nothing readable. This device fetches and decrypts new messages itself. To wake the right devices, the server learns who you chat with; with notifications off, it doesn’t.")
    }

    /// How notifications reach this device.
    @ViewBuilder private var delivery: some View {
        switch notifications.push {
        case .on:
            HStack {
                Text("Delivery").font(.system(size: 16))
                Spacer()
                Text("Instant").font(.system(size: 14.5)).foregroundStyle(Palette.secondary)
            }
        case .registering:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Connecting…")
            }
        case .serverCantPush:
            note("Your server isn't set up to wake Apple devices. \(withoutPush)")
        case .notSigned:
            note("Waking this device takes Apple's push service, and this copy of Qchat isn't signed for it (that needs a paid Apple developer account). \(withoutPush)")
        case .failed(let message):
            Label(message, systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Button("Try again") { Task { await model.setUpNotifications() } }
        case .unknown:
            EmptyView()
        }
    }

    private var withoutPush: String {
        #if os(macOS)
        return "Notifications come while Qchat is running, also with its window closed."
        #else
        return "Notifications come while Qchat is open or sharing your location, and when iOS lets it check in the background now and then."
        #endif
    }

    private func note(_ text: String) -> some View {
        Label {
            Text(text).font(.callout)
        } icon: {
            Image(systemName: "info.circle").foregroundStyle(.secondary)
        }
    }

    private var systemSettingsName: String {
        #if os(macOS)
        return "System Settings"
        #else
        return "Settings"
        #endif
    }

    private func openSystemSettings() {
        #if os(iOS)
        let url = URL(string: UIApplication.openNotificationSettingsURLString)
        #else
        let id = Bundle.main.bundleIdentifier ?? ""
        let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(id)")
        #endif
        if let url { openURL(url) }
    }
}

private struct KeyItem: Identifiable {
    let key: String
    var id: String { key }
}

/// Deleting the account asks for the username, so it can't happen by accident.
struct DeleteAccountView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    var onDeleted: () -> Void

    @State private var typed = ""
    @State private var working = false
    @State private var error: String?

    private var username: String { model.account?.username ?? "" }

    var body: some View {
        KitSheet(title: "Delete account", locked: working) {
            KitCard(padding: 14) {
                VStack(alignment: .leading, spacing: 8) {
                    Label("This can't be undone", systemImage: "exclamationmark.octagon.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.danger)
                    Text("You'll leave every chat and group, your messages on this device are erased, and the username \(username) becomes free for anyone to take. Your recovery key stops working.")
                        .font(.system(size: 14.5))
                        .foregroundStyle(Palette.text)
                }
            }
            KitLabel("Type \(username) to confirm")
            KitCard(padding: 14) {
                TextField("Username", text: $typed)
                    .font(.system(size: 16))
                    .foregroundStyle(Palette.text)
                    .autocorrectionDisabled()
                    .designFields()
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    #endif
            }
            if let error { KitFoot(error).foregroundStyle(Palette.danger) }
            KitDanger("Delete account", working: working, disabled: typed.trimmingCharacters(in: .whitespaces).lowercased() != username) {
                Task { await delete() }
            }
        }
    }

    private func delete() async {
        working = true
        defer { working = false }
        do {
            try await model.deleteAccount()
            onDeleted()
            dismiss()
        } catch {
            self.error = error.userMessage
        }
    }
}

struct SafetyNumberView: View {
    let number: SafetyNumber

    /// 12 groups of five digits as three rows of four.
    private var rows: String {
        let groups = number.digits.split(separator: " ").map(String.init)
        return stride(from: 0, to: groups.count, by: 4)
            .map { groups[$0..<min($0 + 4, groups.count)].joined(separator: "  ") }
            .joined(separator: "\n")
    }

    var body: some View {
        VStack(spacing: 16) {
            if let image = qrCode(number.qrPayload) {
                Image(decorative: image, scale: 1)
                    .interpolation(.none)
                    .resizable()
                    .scaledToFit()
                    .frame(width: 180, height: 180)
                    .accessibilityLabel("Safety number QR code")
            }
            Text(rows)
                .font(.body.monospaced())
                .multilineTextAlignment(.center)
                .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
    }

    private func qrCode(_ payload: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(payload.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)) else { return nil }
        return CIContext().createCGImage(output, from: output.extent)
    }
}

/// A row on You: an icon tile, what's there, a line about it, and a value.
private struct HomeRow<Destination: View>: View {
    let title: String
    let hint: String
    var value: String = ""
    let systemImage: String
    let tint: Color
    var last = false
    @ViewBuilder var destination: () -> Destination

    var body: some View {
        NavigationLink(destination: destination) {
            HStack(spacing: 14) {
                IconTile(systemImage: systemImage, tint: tint)
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(title).font(.system(size: 16, weight: .medium))
                        Text(hint)
                            .font(.system(size: 12.5))
                            .foregroundStyle(Palette.secondary)
                            .lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if !value.isEmpty {
                        Text(value).font(.system(size: 14)).foregroundStyle(Palette.secondary)
                    }
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Palette.secondary)
                }
                .frame(maxHeight: .infinity)
                .overlay(alignment: .bottom) {
                    if !last { Rectangle().fill(Palette.line).frame(height: 1) }
                }
            }
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 14)
            // At least 62 pt, taller when the text is large.
            .frame(minHeight: 62)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
    }
}
