import SwiftUI
#if os(iOS)
import SafariServices
#endif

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
    @State private var hand = LinkInHand()
    /// The held link, once it's known what to say about it.
    @State private var held: LinkCheck?
    /// Chosen in the held link's actions, for when those are gone.
    @State private var opening: URL?

    func body(content: Content) -> some View {
        content
            .environment(\.openURL, OpenURLAction { url in
                // Letting go of a held link counts as a tap on it too.
                guard active, hand.url == nil else { return .discarded }
                guard ["http", "https"].contains(url.scheme) else { return .systemAction }
                open(url)
                return .handled
            })
            .environment(\.linkInHand, hand)
            .onChange(of: hand.url) { _, url in
                guard let url else { return }
                Task {
                    held = await model.checkLink(url.absoluteString)
                    if held == nil { hand.url = nil }
                }
            }
            .sheet(item: $asking) { LinkQuestion(check: $0) }
            .sheet(item: $held, onDismiss: {
                hand.url = nil
                if let url = opening { open(url) }
                opening = nil
            }) { check in
                LinkActions(check: check) { opening = URL(string: check.url) }
            }
    }

    private func open(_ url: URL) {
        Task {
            guard let check = await model.checkLink(url.absoluteString) else { return }
            if check.ask { asking = check } else { openOutside(url) }
        }
    }
}

/// What can be done with a link that's held: see where it goes, open it
/// (after the usual question), or keep it.
private struct LinkActions: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let check: LinkCheck
    let open: () -> Void
    @State private var contentHeight: CGFloat = 300

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                KitCard(padding: 14) { LinkAddress(check: check) }
                KitCard {
                    row("Open link", "arrow.up.right.square", action: open)
                    KitSeparator()
                    row("Copy link", "doc.on.doc") {
                        Clipboard.copy(check.url)
                        model.showToast("Link copied")
                    }
                    #if os(iOS)
                    KitSeparator()
                    row("Add to Reading List", "eyeglasses") {
                        guard let url = URL(string: check.url) else { return }
                        do {
                            try SSReadingList.default()?.addItem(with: url, title: nil, previewText: nil)
                            model.showToast("Added to your Reading List")
                        } catch {
                            model.showToast("Couldn’t add it to your Reading List")
                        }
                    }
                    #endif
                }
            }
            .foregroundStyle(Palette.text)
            .padding(.horizontal, 16)
            .padding(.top, 28)
            .padding(.bottom, 16)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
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

    private func row(_ label: String, _ symbol: String, action: @escaping () -> Void) -> some View {
        Button {
            action()
            dismiss()
        } label: {
            HStack(spacing: 14) {
                Image(systemName: symbol).font(.system(size: 17, weight: .medium)).frame(width: 24)
                Text(label).font(.system(size: 16, weight: .medium)).frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 54)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// A link's site, and its whole address with the site standing out.
private struct LinkAddress: View {
    let check: LinkCheck

    var body: some View {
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
        }
    }

    private var address: AttributedString {
        var scheme = AttributedString(check.scheme), host = AttributedString(check.host), page = AttributedString(check.page)
        scheme.foregroundColor = Palette.secondary
        host.font = .system(size: 14, weight: .bold)
        page.foregroundColor = Palette.secondary
        return scheme + host + page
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
            LinkAddress(check: check)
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
