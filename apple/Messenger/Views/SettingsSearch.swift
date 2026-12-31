import SwiftUI

// Finds a setting by its name or by another word for it: "dark" finds Theme.
// The Android app has the same list (SettingsSearch.kt).

/// Where a setting is.
enum SettingsPlace: Hashable {
    case profile, status, look, notifications, keywords, privacy, blocked, security, safetyNumbers, devices, account,
         recoveryKey, backup, invite, saved, later, expenses
    // These ask first, over the page that's there.
    case resetIdentity, remove, delete
    // These are on the server, and open in the browser.
    case privacyPolicy, terms
}

struct SettingsEntry: Identifiable {
    /// A page of the settings, as it looks on the first one.
    enum Area {
        case you, profile, look, notifications, privacy, security, devices, account

        var title: String {
            switch self {
            case .you: "You"
            case .profile: "Profile"
            case .look: "Chats and appearance"
            case .notifications: "Notifications"
            case .privacy: "Privacy"
            case .security: "Security"
            case .devices: "Linked devices"
            case .account: "Account"
            }
        }

        var systemImage: String {
            switch self {
            case .you, .profile: "person.crop.circle.fill"
            case .look: "paintpalette.fill"
            case .notifications: "bell.fill"
            case .privacy: "eye.fill"
            case .security: "checkmark.shield.fill"
            case .devices: "laptopcomputer.and.iphone"
            case .account: "key.fill"
            }
        }

        var tint: Color {
            switch self {
            case .you, .profile, .account: Palette.tileSky
            case .look: Palette.tileYellow
            case .notifications: Palette.tilePeach
            case .privacy: Palette.tileLavender
            case .security: Palette.tileMint
            case .devices: Palette.tileApricot
            }
        }
    }

    let title: String
    let area: Area
    /// What else someone may call it.
    let words: String
    let place: SettingsPlace

    var id: String { area.title + "/" + title }
    /// A page of its own, not something on one.
    var isPage: Bool { title == area.title }

    init(_ title: String, _ area: Area, _ place: SettingsPlace, _ words: String = "") {
        self.title = title
        self.area = area
        self.place = place
        self.words = words
    }

    /// Everything there is, in the order of the pages.
    static func all(lock: String, terms: Bool, backups: Bool) -> [SettingsEntry] {
        #if os(macOS)
        let hiding = SettingsEntry("Block screenshots and screen sharing", .security, .security, "capture record hide")
        #else
        let hiding = SettingsEntry("Hide in app switcher", .security, .security, "screenshot recent apps blur")
        #endif
        return [
            SettingsEntry("Profile", .profile, .profile, "me edit"),
            SettingsEntry("Profile picture", .profile, .profile, "photo avatar image stamp animal"),
            SettingsEntry("Your colour", .profile, .profile, "color ink"),
            SettingsEntry("Status", .profile, .status, "busy away what are you up to"),
            SettingsEntry("Show my local time", .profile, .profile, "timezone clock hours"),
            SettingsEntry("Chats and appearance", .look, .look, "display design"),
            SettingsEntry("Theme", .look, .look, "dark light night day mode"),
            SettingsEntry("Ink", .look, .look, "colour color bubbles accent"),
            SettingsEntry("Chat paper", .look, .look, "wallpaper background pattern"),
            SettingsEntry("Expenses in the tab bar", .look, .look, "tabs money bottom add remove hide"),
            SettingsEntry("Notifications", .notifications, .notifications, "alerts push sounds"),
            SettingsEntry("Show names and messages", .notifications, .notifications, "preview lock screen content hide"),
            SettingsEntry("Keywords", .notifications, .keywords, "mentions words alert groups"),
            SettingsEntry("Privacy", .privacy, .privacy),
            SettingsEntry("Read receipts", .privacy, .privacy, "seen ticks read"),
            SettingsEntry("Typing indicators", .privacy, .privacy, "writing dots"),
            SettingsEntry("Link previews", .privacy, .privacy, "links youtube websites cards"),
            SettingsEntry("Blocked", .privacy, .blocked, "block unblock people"),
            SettingsEntry("Security", .security, .security, "safe"),
            SettingsEntry("Lock with \(lock)", .security, .security, "app lock face touch id passcode fingerprint password"),
            hiding,
            SettingsEntry("Panic wipe", .security, .security, "erase emergency"),
            SettingsEntry("Safety numbers", .security, .safetyNumbers, "verify encryption compare keys"),
            SettingsEntry("Linked devices", .devices, .devices, "mac computer ipad phone qr scan"),
            SettingsEntry("Claude", .devices, .devices, "connector ai assistant connect"),
            SettingsEntry("Account", .account, .account),
            SettingsEntry("Username", .account, .account, "name handle"),
            SettingsEntry("Recovery key", .account, .recoveryKey, "password sign in new phone"),
        ] + (backups ? [
            SettingsEntry("Chat backup", .account, .backup, "back up restore history messages reinstall new phone"),
        ] : []) + [
            SettingsEntry("Server", .account, .account, "address host"),
            SettingsEntry("Reset identity", .account, .resetIdentity, "stolen lost device"),
            SettingsEntry("Saved messages", .you, .saved, "bookmarks reminders remind kept starred later"),
            SettingsEntry("Messages to send later", .you, .later, "scheduled schedule send later waiting timed"),
            SettingsEntry("Expenses", .you, .expenses, "money split bills owe paid"),
            SettingsEntry("Invite someone", .you, .invite, "friend code sign up add people"),
        ] + (terms ? [
            SettingsEntry("Privacy policy", .you, .privacyPolicy, "data legal"),
            SettingsEntry("Terms", .you, .terms, "rules conditions legal"),
        ] : []) + [
            SettingsEntry("Remove from this device", .you, .remove, "log out sign out logout leave"),
            SettingsEntry("Delete account", .you, .delete, "close erase"),
        ]
    }

    /// What fits every word of `query`: names that start with it first, then
    /// names with it, then the rest.
    static func matching(_ query: String, lock: String, terms: Bool, backups: Bool) -> [SettingsEntry] {
        let all = all(lock: lock, terms: terms, backups: backups)
        let asked = parts(query)
        guard !asked.isEmpty else { return all }
        func rank(_ entry: SettingsEntry) -> Int? {
            let name = parts(entry.title)
            let rest = parts(entry.words) + parts(entry.area.title)
            guard asked.allSatisfy({ ask in (name + rest).contains { $0.hasPrefix(ask) } }) else { return nil }
            if let first = name.first, first.hasPrefix(asked[0]) { return 0 }
            return asked.contains { ask in name.contains { $0.hasPrefix(ask) } } ? 1 : 2
        }
        return all.enumerated()
            .compactMap { i, entry in rank(entry).map { (rank: $0, i: i, entry: entry) } }
            .sorted { ($0.rank, $0.i) < ($1.rank, $1.i) }
            .map(\.entry)
    }

    private static func parts(_ text: String) -> [String] {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .split { !$0.isLetter && !$0.isNumber }
            .map(String.init)
    }
}

/// The settings that fit what's being looked for, each with the page it's on.
struct SettingsResults<Page: View>: View {
    let query: String
    let lock: String
    let terms: Bool
    let backups: Bool
    /// For the ones that ask first, and those in the browser.
    let ask: (SettingsPlace) -> Void
    @ViewBuilder let page: (SettingsPlace) -> Page

    var body: some View {
        let found = SettingsEntry.matching(query, lock: lock, terms: terms, backups: backups)
        ScrollView {
            Group {
                if found.isEmpty {
                    Text("Nothing here called “\(query.trimmingCharacters(in: .whitespaces))”")
                        .font(.system(size: 15))
                        .foregroundStyle(Palette.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.top, 40)
                        .frame(maxWidth: .infinity)
                } else {
                    KitCard(radius: 24) {
                        ForEach(found) { entry in
                            row(entry, last: entry.id == found.last?.id)
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 24)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.immediately)
        .background { HomeGround().ignoresSafeArea() }
    }

    @ViewBuilder
    private func row(_ entry: SettingsEntry, last: Bool) -> some View {
        switch entry.place {
        case .resetIdentity, .remove, .delete, .privacyPolicy, .terms:
            Button { ask(entry.place) } label: { label(entry, last: last) }.buttonStyle(.plain)
        default:
            NavigationLink { page(entry.place) } label: { label(entry, last: last) }.buttonStyle(.plain)
        }
    }

    private func label(_ entry: SettingsEntry, last: Bool) -> some View {
        HStack(spacing: 14) {
            IconTile(systemImage: entry.area.systemImage, tint: entry.area.tint)
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(entry.title).font(.system(size: 16, weight: .medium)).lineLimit(1)
                    if !entry.isPage {
                        Text(entry.area.title).font(.system(size: 12.5)).foregroundStyle(Palette.secondary).lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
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
        .frame(minHeight: 58)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
