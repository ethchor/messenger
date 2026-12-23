import SwiftUI

/// You, at the top of the You tab and of Profile: a black card with the app's
/// Q engraved in it (BigQ). On it are your name, what you're up to, which a tap
/// changes, and buttons to edit your profile and to share your name. A tap on
/// the Q lets your ink run into it, or out again. Android has the same card
/// (MeCard).
struct MeCard<Profile: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(Appearance.self) private var appearance
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @Environment(\.holdStill) private var holdStill
    @Environment(\.colorScheme) private var scheme
    let username: String
    let online: Bool
    /// Where the pencil leads. On Profile itself there's none.
    let profile: (() -> Profile)?
    /// The Q is engraved as You opens, and the ink follows.
    @State private var cut: CGFloat
    @State private var ink: CGFloat = 0

    init(username: String, online: Bool, @ViewBuilder profile: @escaping () -> Profile) {
        self.username = username
        self.online = online
        self.profile = profile
        _cut = State(initialValue: 0)
    }

    private var still: Bool { systemReduceMotion || holdStill }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 26, style: .continuous)
        let poured = still ? (appearance.inkedCard ? 1 : 0) : ink
        ZStack(alignment: .topTrailing) {
            BigQ(colors: appearance.ink.flow, cut: still ? 1 : cut, ink: poured, still: still)
                .contentShape(Rectangle())
                .onTapGesture { appearance.inkedCard.toggle() }
            NavigationLink { StatusPage(back: profile == nil ? "Profile" : "You") } label: {
                ZStack {
                    words(Palette.cream, soft: 0.76)
                        .mask { BigQ.Letter(cut: poured, around: true).fill(style: BigQ.Letter.fill) }
                    // Dark where they're on the ink.
                    words(Palette.ink, soft: 0.86)
                        .mask { BigQ.Letter(cut: poured) }
                        .accessibilityHidden(true)
                }
                .contentShape(WordsArea())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Changes your status")
            buttons.padding(12)
        }
        .frame(height: 140)
        .clipShape(shape)
        // On a black page too, it has an edge.
        .overlay(shape.strokeBorder(.white.opacity(scheme == .dark ? 0.13 : 0.06), lineWidth: 1).allowsHitTesting(false))
        .sensoryFeedback(.impact(weight: .light), trigger: appearance.inkedCard)
        .onChange(of: appearance.inkedCard) { _, inked in
            withAnimation(.easeInOut(duration: 1)) { ink = inked ? 1 : 0 }
        }
        .onAppear {
            // On Profile it's the card you just saw: it's all there already.
            if profile == nil { ink = appearance.inkedCard ? 1 : 0 }
        }
        .task {
            guard profile != nil else { return }
            // Once the page is there to be seen.
            try? await Task.sleep(for: .milliseconds(200))
            withAnimation(.easeInOut(duration: 1)) { cut = 1 }
            if appearance.inkedCard { withAnimation(.easeInOut(duration: 1).delay(0.4)) { ink = 1 } }
        }
    }

    private func words(_ color: Color, soft: Double) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            if model.bareName(username) != username {
                Text(model.bareName(username)).font(.system(size: 14, weight: .semibold))
            }
            Text("@\(username)")
                .font(.system(size: 30, weight: .bold))
                .displayTracking(30)
                .minimumScaleFactor(0.6)
            TimelineView(.everyMinute) { context in
                Text(line(at: context.date))
                    .font(.system(size: 14, weight: .medium))
                    .opacity(soft)
            }
        }
        .lineLimit(1)
        .foregroundStyle(color)
        .padding(EdgeInsets(top: 0, leading: 18, bottom: 16, trailing: 96))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
    }

    /// Where a tap is for the words. The rest of the card is the Q's.
    private struct WordsArea: Shape {
        func path(in rect: CGRect) -> Path {
            Path(CGRect(x: rect.minX, y: rect.maxY - 92, width: 210, height: 92))
        }
    }

    /// "In a meeting until 2:30 PM", in words only.
    private func line(at now: Date) -> String {
        let status = model.status(username, at: now)?.words(now: now)
        if online { return status ?? "What are you up to?" }
        return ["Offline", status].compactMap { $0 }.joined(separator: " · ")
    }

    private var buttons: some View {
        HStack(spacing: 8) {
            if let profile {
                NavigationLink { profile() } label: { icon("pencil") }
                    .accessibilityLabel("Edit profile")
            }
            ShareLink(item: "@\(username)", message: Text("Find me on Messenger: @\(username)")) { icon("square.and.arrow.up", up: 1) }
                .accessibilityLabel("Share @\(username)")
        }
        .buttonStyle(PressScale())
    }

    private func icon(_ symbol: String, up: CGFloat = 0) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 15, weight: .semibold))
            .offset(y: -up)
            .foregroundStyle(Palette.ink)
            .frame(width: 35, height: 35)
            .background(Palette.cream, in: Circle())
            // Easier to hit than it looks.
            .contentShape(Rectangle().inset(by: -4))
    }
}

extension MeCard where Profile == EmptyView {
    /// The same card, at the top of Profile.
    init(username: String, online: Bool) {
        self.username = username
        self.online = online
        profile = nil
        _cut = State(initialValue: 1)
    }
}
