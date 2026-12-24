import SwiftUI

/// Holding a chat in the list, as designed: a sheet with the chat's stamp,
/// name and status, then three cards (read, pin, archive · mute, lock ·
/// block or exit, clear, delete). Mute opens its choices in place, the red
/// ones ask first, in the sheet, and a pinned chat's icon and colour are
/// picked there too.
struct ChatActionsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let conversation: ConversationSummary
    @State private var muteOpen = false
    @State private var levelOpen = false
    @State private var confirm: ChatConfirm?
    /// Picking the icon and the colour for its card.
    @State private var iconsOpen = false
    @State private var emojiOpen = false

    private var isUnread: Bool { conversation.unread > 0 || conversation.markedUnread }

    /// The chat as it is now: what's picked for its card shows at once.
    private var chat: ConversationSummary { model.conversations.first { $0.id == conversation.id } ?? conversation }

    private var status: String {
        if conversation.kind == .group { return "Group · \(conversation.memberCount) members" }
        return "@\(conversation.title)"
    }

    /// The content's height, so the sheet opens just tall enough for it.
    @State private var contentHeight: CGFloat = 560

    var body: some View {
        ScrollView {
        VStack(alignment: .leading, spacing: 12) {
            if iconsOpen && confirm == nil {
                preview
            } else {
                HStack(spacing: 12) {
                    Avatar(title: conversation.title, isGroup: conversation.kind == .group, size: 52, stamp: true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.name(of: conversation)).font(.display(21)).lineLimit(1)
                        Text(status).font(.system(size: 13.5)).foregroundStyle(Palette.secondary).lineLimit(1)
                    }
                }
                .padding(.horizontal, 4)
                .padding(.top, 2)
                .padding(.bottom, 4)
            }
            if let confirm {
                confirmStep(confirm)
            } else if iconsOpen {
                icons
            } else {
                cards
            }
        }
        .foregroundStyle(Palette.text)
        .padding(.horizontal, 16)
        .padding(.top, 22)
        .padding(.bottom, 20)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
        // Scrolls only when it doesn't fit (very large text).
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.home.ignoresSafeArea())
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: muteOpen)
        .animation(.spring(response: 0.35, dampingFraction: 0.85), value: levelOpen)
        .animation(.easeOut(duration: 0.2), value: confirm?.id)
        .animation(.easeOut(duration: 0.2), value: iconsOpen)
        .sheet(isPresented: $emojiOpen) {
            EmojiPicker(title: "Icon") { emoji in Task { await model.setIcon(conversation.id, emoji) } }
        }
        #if os(iOS)
        .presentationDetents([.height(contentHeight)])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(minWidth: 380, minHeight: 520)
        #endif
    }

    @ViewBuilder private var cards: some View {
        let id = conversation.id
        card {
            row(isUnread ? "Mark as read" : "Mark as unread", isUnread ? "envelope.open" : "envelope.badge") {
                Task { await model.setRead(id, isUnread) }
                dismiss()
            }
            if !conversation.archived {
                KitSeparator()
                row(conversation.pinned ? "Unpin" : "Pin", conversation.pinned ? "pin.slash" : "pin") {
                    Task { await model.setPinned(id, !conversation.pinned) }
                    dismiss()
                }
            }
            if conversation.pinned && !conversation.archived {
                KitSeparator()
                row("Icon and colour", "sparkles", icon: PinnedCard.icon(for: chat, model: model), on: PinnedCard.colour(for: chat, model: model)) { iconsOpen = true }
            }
            KitSeparator()
            row(conversation.archived ? "Unarchive" : "Archive", conversation.archived ? "tray.and.arrow.up" : "archivebox") {
                Task { await model.setArchived(id, !conversation.archived) }
                dismiss()
            }
        }
        card {
            row(conversation.mutedUntilMs == nil ? "Mute" : "Muted", "bell.slash", value: muteValue) { muteOpen.toggle() }
            if muteOpen {
                FlowRow(spacing: 6) {
                    muteChip("Off", on: conversation.mutedUntilMs == nil) { await model.unmute(id) }
                    muteChip("8 hours", on: false) { await model.mute(id, for: 8 * 3600) }
                    muteChip("1 week", on: false) { await model.mute(id, for: 7 * 24 * 3600) }
                    muteChip("Always", on: conversation.mutedUntilMs == mutedForever()) { await model.mute(id, for: nil) }
                }
                .padding(.leading, 54)
                .padding(.trailing, 14)
                .padding(.bottom, 12)
                .transition(.opacity)
            }
            if conversation.kind == .group {
                KitSeparator()
                row("Notify me about", "bell", value: conversation.level == .all ? "All" : "Mentions") { levelOpen.toggle() }
                if levelOpen {
                    FlowRow(spacing: 6) {
                        ForEach([NotificationLevel.all, .forUs], id: \.self) { level in
                            muteChip(level.title, on: conversation.level == level) { await model.setLevel(id, level) }
                        }
                    }
                    .padding(.leading, 54)
                    .padding(.trailing, 14)
                    .padding(.bottom, 12)
                    .transition(.opacity)
                }
            }
            KitSeparator()
            row(conversation.locked ? "Unlock chat" : "Lock chat", conversation.locked ? "lock.open" : "lock") {
                Task { await model.setLocked(id, !conversation.locked) }
                dismiss()
            }
        }
        card {
            if conversation.kind == .group {
                if conversation.active && !conversation.leaving {
                    row("Exit group", "rectangle.portrait.and.arrow.right", danger: true) { confirm = .exitGroup(conversation) }
                    KitSeparator()
                }
            } else if conversation.blocked {
                row("Unblock \(model.name(of: conversation))", "hand.raised.slash") {
                    Task { await model.setBlocked(conversation.title, false) }
                    dismiss()
                }
                KitSeparator()
            } else {
                row("Block \(model.name(of: conversation))", "hand.raised", danger: true) { confirm = .block(conversation) }
                KitSeparator()
            }
            row("Clear chat", "eraser", danger: true) { confirm = .clear(conversation) }
            KitSeparator()
            row("Delete chat", "trash", danger: true) { confirm = .delete(conversation) }
        }
    }

    /// Its card, laid flat, with what's picked below.
    private var preview: some View {
        let icon = PinnedCard.icon(for: chat, model: model)
        let colour = PinnedCard.colour(for: chat, model: model)
        return HStack(spacing: 12) {
            Avatar(title: chat.title, isGroup: chat.kind == .group, size: 52, stamp: true)
                .overlay(RoundedRectangle(cornerRadius: 17, style: .continuous).stroke(Palette.ink, lineWidth: 1.5))
            VStack(alignment: .leading, spacing: 2) {
                Text(model.name(of: chat)).font(.display(21)).lineLimit(1)
                Text(status).font(.system(size: 13.5)).opacity(0.82).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            CardSticker(icon: icon, size: 52).id(icon)
        }
        .foregroundStyle(Palette.ink)
        .padding(14)
        .background(Color(rgb: colour), in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .animation(.easeOut(duration: 0.2), value: colour)
        .accessibilityElement(children: .combine)
    }

    /// The colours for its card, then the drawings, then any emoji.
    @ViewBuilder private var icons: some View {
        let picked = CardIcon(picked: chat.icon)
        let colour = chat.cardColour.flatMap(CardColour.init)
        card {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 6), spacing: 4) {
                swatch(nil, PinnedCard.automaticColour(for: chat, model: model), on: colour == nil)
                ForEach(CardColour.allCases, id: \.self) { swatch($0, $0.rgb, on: colour == $0) }
            }
            .padding(10)
        }
        card {
            row("Automatic", "wand.and.stars", detail: "Shows how the chat is doing: unread, muted, live", checked: picked == nil) { pick(nil) }
        }
        card {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 6), spacing: 4) {
                ForEach(ShapeKind.picks, id: \.self) { kind in
                    let on = picked == .drawing(kind)
                    Button { pick(kind.rawValue) } label: {
                        // Only the picked one moves.
                        CardSticker(icon: .drawing(kind), size: 38)
                            .environment(\.holdStill, !on)
                            .frame(maxWidth: .infinity, minHeight: 52)
                            .background(on ? Palette.marigold.opacity(0.28) : .clear, in: RoundedRectangle(cornerRadius: 15, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous).strokeBorder(on ? Palette.text : .clear, lineWidth: 1.5))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(kind.title)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
            .padding(10)
        }
        card {
            if case .emoji = picked {
                row("Any emoji", "face.smiling", icon: picked) { emojiOpen = true }
            } else {
                row("Any emoji", "face.smiling") { emojiOpen = true }
            }
        }
    }

    /// The sheet stays open: icon and colour go together, and the card is up there to see.
    private func pick(_ icon: String?) {
        Task { await model.setIcon(conversation.id, icon) }
    }

    /// A colour to pick; nil is the app's choice, `rgb` now.
    private func swatch(_ colour: CardColour?, _ rgb: UInt32, on: Bool) -> some View {
        Button { Task { await model.setCardColour(conversation.id, colour) } } label: {
            Circle()
                .fill(Color(rgb: rgb))
                .frame(width: 34, height: 34)
                .overlay {
                    if colour == nil {
                        Image(systemName: "wand.and.stars").font(.system(size: 15, weight: .medium)).foregroundStyle(Palette.ink)
                    }
                }
                .padding(5)
                .overlay(Circle().strokeBorder(on ? Palette.text : .clear, lineWidth: 2))
                .frame(maxWidth: .infinity, minHeight: 46)
                .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(colour?.title ?? "Automatic colour")
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private var muteValue: String {
        guard let until = conversation.mutedUntilMs else { return "Off" }
        if until == mutedForever() { return "Always" }
        return "Until " + Date(timeIntervalSince1970: TimeInterval(until) / 1000).formatted(date: .abbreviated, time: .shortened)
    }

    private func confirmStep(_ confirm: ChatConfirm) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(confirm.title(model)).font(.display(24))
            Text(confirm.message)
                .font(.system(size: 15))
                .lineSpacing(3)
                .foregroundStyle(Palette.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button { self.confirm = nil } label: {
                    Text("Cancel")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .frame(maxWidth: .infinity, minHeight: 54)
                        .overlay(Capsule().strokeBorder(Palette.text, lineWidth: 1.5))
                }
                .buttonStyle(PressScale())
                Button { Task { await perform(confirm) } } label: {
                    Text(confirm.button)
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity, minHeight: 54)
                        .background(Color(rgb: 0xD92D20), in: Capsule())
                }
                .buttonStyle(PressScale())
            }
            .padding(.top, 4)
        }
        .padding(.horizontal, 4)
        .padding(.top, 4)
        .transition(.opacity)
    }

    private func perform(_ confirm: ChatConfirm) async {
        switch confirm {
        case .block(let c): await model.setBlocked(c.title, true)
        case .clear(let c): await model.clearChat(c.id)
        case .delete(let c): await model.deleteChat(c.id)
        case .exitGroup(let c): try? await model.leave(c.id)
        }
        dismiss()
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(spacing: 0) { content() }
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(Kit.cardLine))
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }

    private func row(_ label: String, _ symbol: String, detail: String? = nil, value: String = "", icon: CardIcon? = nil, on card: UInt32? = nil, checked: Bool = false, danger: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: symbol)
                    .font(.system(size: 17, weight: .medium))
                    .frame(width: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(label).font(.system(size: 16, weight: .medium))
                    if let detail {
                        Text(detail).font(.system(size: 13)).foregroundStyle(Palette.secondary).multilineTextAlignment(.leading)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if !value.isEmpty {
                    Text(value).font(.system(size: 14)).foregroundStyle(Palette.secondary)
                }
                if let icon {
                    CardSticker(icon: icon, size: card == nil ? 28 : 24)
                        .environment(\.holdStill, true)
                        .padding(card == nil ? 0 : 5)
                        .background(card.map { Color(rgb: $0) } ?? .clear, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                }
                if checked {
                    Image(systemName: "checkmark").font(.system(size: 15, weight: .bold))
                }
            }
            .foregroundStyle(danger ? Palette.danger : Palette.text)
            .padding(.horizontal, 16)
            .padding(.vertical, detail == nil ? 0 : 10)
            .frame(minHeight: 54)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func muteChip(_ title: String, on: Bool, _ work: @escaping () async -> Void) -> some View {
        Button {
            Task { await work(); dismiss() }
        } label: {
            Text(title)
                .font(.system(size: 13.5, weight: .semibold))
                .foregroundStyle(on ? Palette.home : Palette.text)
                .padding(.horizontal, 13)
                .frame(height: 34)
                .background(on ? Palette.text : .clear, in: Capsule())
                .overlay(Capsule().strokeBorder(on ? Palette.text : Palette.line, lineWidth: 1.5))
        }
        .buttonStyle(PressScale())
    }
}

/// A chat to show the actions sheet for.
struct HeldChat: Identifiable {
    let conversation: ConversationSummary
    var id: String { conversation.id }
}

extension View {
    /// A tap opens a pinned chat. Letting go after holding it counts as a tap
    /// too, so not while its actions are up: that opened the chat behind them.
    func opensUnlessHeld(_ held: HeldChat?, open: @escaping () -> Void) -> some View {
        onTapGesture { if held == nil { open() } }
    }

    /// Holding a chat: the actions sheet on iPhone and iPad, the menu on the Mac.
    func chatActions(_ conversation: ConversationSummary, confirm: Binding<ChatConfirm?>, held: Binding<HeldChat?>) -> some View {
        #if os(macOS)
        contextMenu { ChatActionsMenu(conversation: conversation, confirm: confirm) }
        #else
        simultaneousGesture(
            LongPressGesture(minimumDuration: 0.4).onEnded { _ in held.wrappedValue = HeldChat(conversation: conversation) }
        )
        .sensoryFeedback(.impact(weight: .medium), trigger: held.wrappedValue?.id == conversation.id)
        #endif
    }
}
