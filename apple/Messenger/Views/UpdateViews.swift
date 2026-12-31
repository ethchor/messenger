import SwiftUI

/// When the server doesn't take this version any more: a black card, with the Q
/// of the card on You, over the chats, which can't be used until then. Nothing
/// on the device is touched. Android has the same (UpdateScreens.kt).
struct UpdateRequiredView: View {
    @Environment(Appearance.self) private var appearance
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @Environment(\.holdStill) private var holdStill
    @Environment(\.openURL) private var openURL
    @State private var cut: CGFloat = 0
    @State private var shown = false

    private var still: Bool { systemReduceMotion || holdStill }

    var body: some View {
        ZStack(alignment: .bottom) {
            // Takes every touch, so none gets to the chats.
            Color.black.opacity(shown ? 0.5 : 0)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture {}
                .accessibilityHidden(true)
            if shown {
                card.transition(still ? .opacity : .move(edge: .bottom).combined(with: .opacity))
            }
        }
        .accessibilityAddTraits(.isModal)
        .task {
            withAnimation(.spring(duration: 0.5, bounce: 0.15)) { shown = true }
            try? await Task.sleep(for: .milliseconds(350))
            withAnimation(.easeInOut(duration: 1)) { cut = 1 }
        }
    }

    private var card: some View {
        let shape = RoundedRectangle(cornerRadius: 34, style: .continuous)
        return VStack(alignment: .leading, spacing: 8) {
            Text("Time for a new Qchat")
                .font(.display(30, weight: 700))
                .displayTracking(30)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            Text("This version is too old to use. Your chats stay on this \(AppUpdates.device).")
                .font(.system(size: 16))
                .opacity(0.76)
                .fixedSize(horizontal: false, vertical: true)
            if let url = AppUpdates.url {
                Button { openURL(url) } label: { Text("Update Qchat").frame(maxWidth: .infinity) }
                    .buttonStyle(.marigold)
                    .padding(.top, 12)
            } else {
                Text(AppUpdates.whoToAsk)
                    .font(.system(size: 16, weight: .semibold))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 4)
            }
        }
        .foregroundStyle(Palette.cream)
        .padding(EdgeInsets(top: 204, leading: 22, bottom: 24, trailing: 22))
        .frame(maxWidth: 460, alignment: .leading)
        .background { BigQ(colors: appearance.ink.flow, cut: still ? 1 : cut, ink: 0, still: still, down: 46) }
        .clipShape(shape)
        .overlay(shape.strokeBorder(.white.opacity(0.13), lineWidth: 1).allowsHitTesting(false))
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
    }
}

/// On top of the chats when there's a newer version: black, like the card on
/// You. Once closed, it's back with the next version.
struct UpdateCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 22, style: .continuous)
        HStack(spacing: 4) {
            VStack(alignment: .leading, spacing: 2) {
                Text("A new Qchat is here").font(.system(size: 16, weight: .semibold))
                if AppUpdates.url == nil {
                    Text(AppUpdates.whoToAsk)
                        .font(.system(size: 13))
                        .opacity(0.76)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .foregroundStyle(Palette.cream)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            if let url = AppUpdates.url {
                Button { openURL(url) } label: {
                    Text("Update")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 16)
                        .frame(height: 35)
                        .background(Palette.marigold, in: Capsule())
                        .contentShape(Rectangle().inset(by: -4))
                }
                .buttonStyle(PressScale())
            }
            Button { withAnimation { model.closeUpdateCard() } } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(Palette.cream.opacity(0.76))
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel("Not now")
        }
        .padding(.leading, 18)
        .padding(.trailing, 6)
        .frame(minHeight: 60)
        .background(Palette.ink, in: shape)
        .overlay(shape.strokeBorder(.white.opacity(scheme == .dark ? 0.13 : 0.06), lineWidth: 1).allowsHitTesting(false))
    }
}

/// This app's own version, and where a newer one is.
enum AppUpdates {
    /// CFBundleVersion: a whole number that goes up with each version.
    static let build = UInt32(Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "") ?? 0

    static let whoToAsk = "Ask whoever gave you Qchat for the new version."

    #if os(iOS)
    static let device = "phone"
    /// Not in the App Store yet, so there's nowhere to send people.
    static let url: URL? = nil
    #else
    static let device = "Mac"
    static let url: URL? = nil
    #endif
}
