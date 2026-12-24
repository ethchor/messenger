import SwiftUI

/// Whom a report is about and, when it starts from one of their messages, which.
struct ReportTarget: Identifiable {
    let username: String
    var conversationId: String?
    var message: MessageView?

    var id: String { username + "/" + (message?.id ?? "") }
}

/// Reporting someone: why, what happened, whether what they wrote goes along,
/// and whether to block them too. It goes, encrypted, to whoever looks after
/// the server. The Android app has the same (ReportSheet.kt).
struct ReportSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let target: ReportTarget
    /// Once it's sent, for what the sheet came from.
    var sent: () -> Void = {}

    @State private var reason: ReportReason?
    @State private var note = ""
    @State private var wordsToo = true
    @State private var blockToo = true
    /// They're blocked already. Nil until it's known.
    @State private var blocked: Bool?
    @State private var working = false
    @State private var error: String?

    private static let most = 1000

    private var name: String { model.name(target.username) }
    private var hasWords: Bool { target.message?.text.isEmpty == false }

    var body: some View {
        VStack(spacing: 12) {
            HStack {
                Text("Report \(name)").font(.display(22)).lineLimit(1)
                Spacer()
                Button("Cancel") { dismiss() }
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Palette.secondary)
                    .buttonStyle(.plain)
                    .disabled(working)
            }
            .padding(.horizontal, 20)
            ScrollView {
                VStack(spacing: 12) {
                    if let message = target.message { quote(message) }
                    KitCard(radius: 24) {
                        ForEach(Array(reportChoices().enumerated()), id: \.offset) { i, choice in
                            if i > 0 { KitSeparator() }
                            let on = reason == choice.reason
                            Button { reason = choice.reason } label: {
                                HStack(spacing: 12) {
                                    Text(choice.label)
                                        .font(.system(size: 16))
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    PickTick(on: on)
                                }
                                .foregroundStyle(Palette.text)
                                .padding(.horizontal, 14)
                                .frame(minHeight: 54)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(on ? .isSelected : [])
                        }
                    }
                    KitCard(padding: 14) {
                        TextField("What happened? (optional)", text: $note, axis: .vertical)
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.text)
                            .lineLimit(2...6)
                            .textFieldStyle(.plain)
                            .onChange(of: note) { _, new in
                                if new.count > Self.most { note = String(new.prefix(Self.most)) }
                            }
                    }
                    if hasWords || blocked == false {
                        KitCard(radius: 24) {
                            if hasWords {
                                KitToggle("Send this message along", hint: "So it’s clear what this is about", isOn: $wordsToo)
                            }
                            if hasWords && blocked == false { KitSeparator() }
                            if blocked == false {
                                KitToggle("Block \(name) too", hint: "They can’t write to you any more", isOn: $blockToo)
                            }
                        }
                        .toggleStyle(.switch)
                    }
                    KitFoot("It goes encrypted to @\(model.reportsTo ?? ""), who looks after this server: whom it’s about, why, and what you add here. Nothing else from your chats goes along, and no photos. \(name) isn’t told.")
                }
                .padding(.horizontal, 16)
                .disabled(working)
            }
            .scrollDismissesKeyboard(.interactively)
            VStack(spacing: 8) {
                Button { Task { await send() } } label: {
                    Group {
                        if working { ProgressView() } else { Text("Send report") }
                    }
                    .font(.system(size: 17, weight: .bold))
                    .foregroundStyle(reason == nil ? Palette.secondary : Palette.ink)
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .background(reason == nil ? Palette.line : Palette.marigold, in: Capsule())
                }
                .buttonStyle(PressScale())
                .disabled(reason == nil || working)
                if let error {
                    Text(error)
                        .font(.system(size: 12.5))
                        .foregroundStyle(Palette.danger)
                        .multilineTextAlignment(.center)
                }
            }
            .padding(.horizontal, 16)
        }
        .padding(.top, 20)
        .padding(.bottom, 20)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Palette.home.ignoresSafeArea())
        .interactiveDismissDisabled(working)
        .task { blocked = await model.blockedUsers().contains(target.username) }
        #if os(iOS)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(minWidth: 420, minHeight: 620)
        #endif
    }

    private func quote(_ message: MessageView) -> some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 2).fill(Palette.tilePink).frame(width: 4)
            Text(hasWords ? message.textInShort : "Photos, videos or files")
                .font(.system(size: 14))
                .lineSpacing(1)
                .foregroundStyle(Palette.secondary)
                .lineLimit(3)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(Palette.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(Kit.cardLine))
    }

    private func send() async {
        guard let reason else { return }
        working = true
        error = nil
        defer { working = false }
        do {
            try await model.report(target, reason: reason, note: note, withMessage: wordsToo || !hasWords, block: blockToo && blocked == false)
            dismiss()
            sent()
        } catch {
            self.error = error.userMessage
        }
    }
}
