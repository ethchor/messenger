import SwiftUI

// Before a link from a message opens. It leaves the app, for a site that
// could be anyone's: so this shows the whole address and what's odd about it
// (opening.rs in the core), and asks. Nothing here calls a link safe: one
// with nothing odd about it can still be a bad one. The Android app has the
// same (LinkQuestion.kt).

extension LinkCheck: Identifiable {
    public var id: String { url }
}

extension View {
    /// Links in here open once the person agrees, or at once for a site they
    /// chose not to be asked about. Taps count for nothing while not `active`.
    func asksBeforeLinks(active: Bool = true) -> some View {
        modifier(AsksBeforeLinks(active: active))
    }
}

private struct AsksBeforeLinks: ViewModifier {
    @Environment(AppModel.self) private var model
    let active: Bool
    @State private var asking: LinkCheck?

    func body(content: Content) -> some View {
        content
            .environment(\.openURL, OpenURLAction { url in
                guard active else { return .discarded }
                guard ["http", "https"].contains(url.scheme) else { return .systemAction }
                Task {
                    guard let check = await model.checkLink(url.absoluteString) else { return }
                    if check.ask { asking = check } else { openOutside(url) }
                }
                return .handled
            })
            .sheet(item: $asking) { LinkQuestion(check: $0) }
    }
}

/// In the site's own app if it's here, or in the browser.
@MainActor private func openOutside(_ url: URL) {
    #if os(iOS)
    UIApplication.shared.open(url)
    #else
    NSWorkspace.shared.open(url)
    #endif
}

private struct LinkQuestion: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let check: LinkCheck
    @State private var dontAsk = false
    @State private var copied = false
    /// The content's height, so the sheet opens just tall enough for it.
    @State private var contentHeight: CGFloat = 420

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text(check.risky ? "Careful with this link" : "Open this link?")
                    .font(.display(24))
                    .padding(.horizontal, 4)
                    .accessibilityAddTraits(.isHeader)
                KitCard(padding: 14) { site }
                ForEach(check.warnings, id: \.self) { warning in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 14))
                            .foregroundStyle(check.risky ? Palette.danger : Color(rgb: 0xD98E04))
                            .accessibilityHidden(true)
                        Text(warning).font(.system(size: 15, weight: .medium))
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
                }
                Text("It opens outside Messenger, and it could be unsafe. Open it only if you trust it.")
                    .font(.system(size: 15))
                    .lineSpacing(2)
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
                if check.warnings.isEmpty {
                    KitCard { KitToggle("Don’t ask again for \(check.siteName)", isOn: $dontAsk).tint(Palette.marigold) }
                }
                HStack(spacing: 8) {
                    if check.risky {
                        plain("Open anyway", Palette.danger, action: open)
                        main("Don’t open") { dismiss() }
                    } else {
                        plain("Cancel", Palette.text) { dismiss() }
                        main("Open", action: open)
                    }
                }
                .padding(.top, 2)
            }
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 16)
            .padding(.top, 26)
            .padding(.bottom, 20)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
        // Scrolls only when it doesn't fit (very large text).
        .scrollBounceBehavior(.basedOnSize)
        .background(Palette.home.ignoresSafeArea())
        #if os(iOS)
        .presentationDetents([.height(contentHeight)])
        .presentationDragIndicator(.visible)
        .presentationCornerRadius(30)
        #else
        .frame(width: 420, height: contentHeight)
        #endif
    }

    private var site: some View {
        HStack(alignment: .top, spacing: 12) {
            SiteTile(site: check.site, size: 42)
            VStack(alignment: .leading, spacing: 3) {
                Text(check.siteName).font(.system(size: 16, weight: .semibold)).lineLimit(2)
                Text(address)
                    .font(.system(size: 14))
                    .lineLimit(6)
                    .accessibilityLabel(check.url)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                Clipboard.copy(check.url)
                copied = true
            } label: {
                Image(systemName: copied ? "checkmark" : "doc.on.doc")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(copied ? "Copied" : "Copy link")
            .padding(.trailing, -8)
        }
    }

    /// The whole address, with its site standing out.
    private var address: AttributedString {
        var scheme = AttributedString(check.scheme), host = AttributedString(check.host), page = AttributedString(check.page)
        scheme.foregroundColor = Palette.secondary
        host.font = .system(size: 14, weight: .bold)
        page.foregroundColor = Palette.secondary
        return scheme + host + page
    }

    private func open() {
        Task {
            if dontAsk { await model.trustSite(check.url) }
            if let url = URL(string: check.url) { openOutside(url) }
            dismiss()
        }
    }

    private func main(_ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 16, weight: .bold))
                .foregroundStyle(Palette.ink)
                .frame(maxWidth: .infinity, minHeight: 54)
                .background(Palette.marigold, in: Capsule())
        }
        .buttonStyle(PressScale())
    }

    private func plain(_ label: String, _ color: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(color)
                .frame(maxWidth: .infinity, minHeight: 54)
                .overlay(Capsule().strokeBorder(color, lineWidth: 1.5))
        }
        .buttonStyle(PressScale())
    }
}

/// On the Privacy page: the sites that open without asking, while there are
/// any.
struct TrustedSites: View {
    @Environment(AppModel.self) private var model
    @State private var sites: [String] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !sites.isEmpty {
                KitCard {
                    KitButton(label: "Ask before every link again") {
                        Task {
                            await model.askAboutAllSites()
                            sites = await model.trustedSites()
                        }
                    }
                }
                .padding(.top, 8)
                KitFoot("Links to \(sites.formatted()) open without asking.")
            }
        }
        .task { sites = await model.trustedSites() }
    }
}
