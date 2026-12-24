import SwiftUI

// Claude on a computer, among the linked devices: where it's connected,
// letting it in, and changing what it may see (docs/TEAMS.md).

/// The part of Linked devices about Claude.
struct ConnectorsSection: View {
    @Environment(AppModel.self) private var model
    @State private var connectors: [Connector] = []
    @State private var connecting = false
    @State private var error: String?
    /// Goes up to look again.
    @State private var look = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            KitLabel("Claude")
            KitCard(radius: 24) {
                ForEach(connectors, id: \.id) { connector in
                    NavigationLink { ConnectorPage(connector: connector) } label: { row(connector) }
                        .buttonStyle(.plain)
                    KitSeparator()
                }
                KitButton(label: "Connect Claude", weight: .semibold) { connecting = true }
                    .disabled(connectors.count >= Int(maxConnectors()))
            }
            KitFoot("Claude on your computer can read the chats you pick for it, and write in them if you let it. What it reads goes to Anthropic, which makes Claude.")
            if let error {
                Text(error).font(.system(size: 13)).foregroundStyle(Palette.danger).padding(.horizontal, 6)
            }
        }
        .task(id: look) { await watch() }
        .sheet(isPresented: $connecting, onDismiss: { look += 1 }) {
            NavigationStack { LinkDeviceFlow(claude: true) }
                .softEdge()
                #if os(macOS)
                .frame(minWidth: 480, minHeight: 640)
                #endif
        }
    }

    private func row(_ connector: Connector) -> some View {
        HStack(spacing: 14) {
            Image(systemName: "sparkles")
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Palette.ink)
                .frame(width: 44, height: 44)
                .background(Palette.tileApricot, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(connector.name).font(.system(size: 16, weight: .semibold)).lineLimit(1)
                Text(about(connector))
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Image(systemName: "chevron.right")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Palette.secondary)
                .accessibilityHidden(true)
        }
        .foregroundStyle(Palette.text)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .contentShape(Rectangle())
    }

    private func about(_ connector: Connector) -> String {
        guard connector.connected else { return "Connecting. Keep Messenger open for a moment." }
        let chats = connector.chats.count == 1 ? "1 chat" : "\(connector.chats.count) chats"
        return chats + (connector.maySend ? " · reads and writes" : " · reads only")
    }

    /// One that was just let in is heard from within seconds, if its
    /// computer is on.
    private func watch() async {
        while !Task.isCancelled {
            do {
                connectors = try await model.connectors()
                error = nil
            } catch {
                self.error = error.userMessage
            }
            guard connectors.contains(where: { !$0.connected }) else { return }
            try? await Task.sleep(for: .seconds(2))
        }
    }
}

/// What Claude may see and do on one computer.
struct ConnectorChoice: Equatable {
    var chats: Set<String> = []
    var maySend = false
    var withEarlier = true
}

/// Ticking the chats, and the two switches. The same when Claude is let in
/// and when it's changed later.
private struct ConnectorChoices: View {
    @Environment(AppModel.self) private var model
    @Binding var choice: ConnectorChoice
    /// The chats it may see already.
    var already: Set<String> = []
    @State private var chats: [ConversationSummary] = []
    @State private var query = ""

    private static let most = Int(maxConnectorChats())

    private var shown: [ConversationSummary] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return q.isEmpty ? chats : chats.filter { model.isCalled($0, q) }
    }

    /// A chat just picked could bring its messages from before.
    private var picksNew: Bool { already.isEmpty || !choice.chats.isSubset(of: already) }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            KitLabel("Chats Claude may see", trailing: "\(choice.chats.count) of \(Self.most)")
            ComposeSearchField(text: $query, placeholder: "Search chats")
                .padding(.horizontal, -16)
            KitCard(radius: 24) {
                ForEach(Array(shown.enumerated()), id: \.element.id) { i, chat in
                    if i > 0 { KitSeparator() }
                    row(chat)
                }
                if shown.isEmpty {
                    Text(query.isEmpty ? "No chats to pick yet" : "No chat by that name")
                        .font(.system(size: 15))
                        .foregroundStyle(Palette.secondary)
                        .frame(maxWidth: .infinity, minHeight: 54)
                }
            }
            KitFoot("Locked chats and chats in vanish mode stay out.")
            KitCard(radius: 24) {
                KitToggle("Let Claude write too", hint: "As you, and marked “with Claude”", isOn: $choice.maySend)
                if picksNew {
                    KitSeparator()
                    KitToggle("With the messages from before", hint: "Otherwise only what’s written from now on", isOn: $choice.withEarlier)
                }
            }
        }
        .task { await load() }
    }

    private func row(_ chat: ConversationSummary) -> some View {
        let on = choice.chats.contains(chat.id)
        return Button { toggle(chat.id) } label: {
            HStack(spacing: 14) {
                Avatar(title: chat.title, isGroup: chat.kind == .group, size: 40, stamp: true)
                Text(model.name(of: chat))
                    .font(.system(size: 16, weight: .semibold))
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                PickTick(on: on)
            }
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func toggle(_ id: String) {
        if choice.chats.contains(id) {
            choice.chats.remove(id)
        } else if choice.chats.count >= Self.most {
            model.showToast("Claude can have up to \(Self.most) chats")
        } else {
            choice.chats.insert(id)
        }
    }

    /// Those it has first, then the rest, the latest active first.
    private func load() async {
        let others = (try? await model.chatsForConnector()) ?? []
        let has = model.conversations.filter { already.contains($0.id) }
        chats = has + others.filter { !already.contains($0.id) }
    }
}

/// The big button under the choices.
private struct ConnectorButton: View {
    let label: String
    let enabled: Bool
    let working: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Group {
                if working { ProgressView() } else { Text(label) }
            }
            .font(.system(size: 17, weight: .bold))
            .foregroundStyle(enabled ? Palette.ink : Palette.secondary)
            .frame(maxWidth: .infinity, minHeight: 56)
            .background(enabled ? Palette.marigold : Palette.line, in: Capsule())
        }
        .buttonStyle(PressScale())
        .disabled(!enabled || working)
    }
}

/// After Claude's code was scanned or pasted: what it may see, and Connect.
struct ConnectorApproval: View {
    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    let code: String
    let name: String
    let onDone: () -> Void
    @State private var choice = ConnectorChoice()
    @State private var working = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                Text("Connect “\(name)”?")
                    .font(.display(24, weight: 700))
                    .fixedSize(horizontal: false, vertical: true)
                Text("Connect only a computer of your own. Claude sees the chats you pick here and no others, and what it reads there goes to Anthropic, like anything you ask Claude about.")
                    .font(.system(size: 15))
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                ConnectorChoices(choice: $choice)
            }
            .foregroundStyle(Palette.text)
            .padding(16)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .background(Palette.home.ignoresSafeArea())
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 8) {
                ConnectorButton(label: choice.chats.isEmpty ? "Pick a chat" : "Connect", enabled: !choice.chats.isEmpty, working: working) {
                    Task { await connect() }
                }
                if let error {
                    Text(error).font(.system(size: 13)).foregroundStyle(Palette.danger).multilineTextAlignment(.center)
                }
            }
            .padding(16)
            .background(.ultraThinMaterial)
        }
    }

    private func connect() async {
        guard await lock.confirmOwner(reason: "Let Claude into the chats you picked") else { return }
        working = true
        defer { working = false }
        do {
            try await model.approveConnector(code, choice)
            onDone()
        } catch {
            self.error = error.userMessage
        }
    }
}

/// One computer Claude is connected on: what it may see, and ending it.
private struct ConnectorPage: View {
    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(\.dismiss) private var dismiss
    let connector: Connector
    @State private var choice: ConnectorChoice
    @State private var ending = false
    @State private var working = false
    @State private var error: String?

    init(connector: Connector) {
        self.connector = connector
        _choice = State(initialValue: ConnectorChoice(chats: Set(connector.chats), maySend: connector.maySend))
    }

    private var before: Set<String> { Set(connector.chats) }
    private var changed: Bool { choice.chats != before || choice.maySend != connector.maySend }

    var body: some View {
        DesignPage("Claude", back: "Devices") {
            Text(connector.name)
                .font(.display(24, weight: 700))
                .foregroundStyle(Palette.text)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 4)
            ConnectorChoices(choice: $choice, already: before)
            ConnectorButton(label: "Save", enabled: changed && !choice.chats.isEmpty, working: working) {
                Task { await save() }
            }
            .padding(.top, 4)
            if choice.chats.isEmpty { KitFoot("To take every chat away, disconnect it.") }
            if let error {
                Text(error).font(.system(size: 13)).foregroundStyle(Palette.danger).padding(.horizontal, 6)
            }
            KitCard(radius: 24) {
                KitButton(label: "Disconnect", color: Palette.danger, weight: .semibold, centred: true) { ending = true }
            }
            .padding(.top, 8)
            .disabled(working)
        }
        .confirmationDialog("Disconnect “\(connector.name)”?", isPresented: $ending, titleVisibility: .visible) {
            Button("Disconnect", role: .destructive) { Task { await end() } }
        } message: {
            Text("The chats are erased from that computer once it’s online. What Claude has read already stays in your conversations with Claude.")
        }
    }

    private func save() async {
        // Asked for only to let Claude see or do more.
        let more = !choice.chats.isSubset(of: before) || (choice.maySend && !connector.maySend)
        if more {
            guard await lock.confirmOwner(reason: "Change what Claude may see") else { return }
        }
        await run { try await model.setConnector(connector.id, choice) }
    }

    private func end() async {
        await run { try await model.removeConnector(connector.id) }
    }

    private func run(_ work: () async throws -> Void) async {
        working = true
        defer { working = false }
        do {
            try await work()
            dismiss()
        } catch {
            self.error = error.userMessage
        }
    }
}
