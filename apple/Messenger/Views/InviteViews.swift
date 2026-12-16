import SwiftUI

/// You → Invite someone: a code for a friend to sign up with, on a server
/// that lets people in by invitation.
struct InvitePage: View {
    @Environment(AppModel.self) private var model
    @State private var invite: Invite?
    /// Whether the server asks for codes; nil until it says.
    @State private var inviteOnly: Bool?
    @State private var working = false
    @State private var problem: String?

    var body: some View {
        DesignPage("Invite someone") {
            if inviteOnly == false {
                KitFoot("Anyone can sign up on \(host), so nobody needs a code here: tell them to download Messenger and use that server.")
            }
            KitCard(radius: 24) {
                VStack(spacing: 6) {
                    Text(invite?.code ?? "XXXX-XXXX-XXXX-XXXX")
                        .font(.system(size: 26, weight: .semibold, design: .monospaced))
                        .foregroundStyle(invite == nil ? Palette.secondary : Palette.text)
                        .lineLimit(1)
                        .minimumScaleFactor(0.6)
                        .textSelection(.enabled)
                        .accessibilityLabel(invite.map { "Invite code \($0.code)" } ?? "No code yet")
                    if let invite {
                        Text(expiry(of: invite))
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.secondary)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 22)
                .padding(.horizontal, 14)
                if let invite {
                    KitSeparator()
                    KitButton(label: "Copy") {
                        Clipboard.copy(invite.code)
                        model.showToast("Copied")
                    }
                    KitSeparator()
                    ShareLink(item: message(for: invite)) {
                        Text("Share")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.text)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 14)
                            .frame(minHeight: 54)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                KitSeparator()
                KitButton(label: invite == nil ? "Make a code" : "Make another", weight: .semibold) {
                    Task { await make() }
                }
                .disabled(working)
            }
            if working {
                ProgressView().frame(maxWidth: .infinity)
            }
            if let problem {
                Text(problem).foregroundStyle(Palette.danger).font(.footnote)
            }
            KitFoot("A code works once, for a week. Whoever has it can sign up, so send it only to the person it's for. You can have ten waiting at a time.")
        }
        .task {
            inviteOnly = try? await model.serverInviteOnly()
        }
    }

    private var host: String {
        let server = model.account?.serverUrl ?? model.serverURL
        return URL(string: server)?.host() ?? server
    }

    private func expiry(of invite: Invite) -> String {
        let date = Date(timeIntervalSince1970: Double(invite.expiresAtMs) / 1000)
        return "Works once, until \(date.formatted(.dateTime.day().month(.wide)))"
    }

    private func message(for invite: Invite) -> String {
        let server = model.account?.serverUrl ?? model.serverURL
        return "Join me on Messenger. Server: \(server). Invite code: \(invite.code) (it works once, for a week)."
    }

    private func make() async {
        working = true
        defer { working = false }
        do {
            invite = try await model.createInvite()
            problem = nil
        } catch {
            problem = error.userMessage
        }
    }
}
