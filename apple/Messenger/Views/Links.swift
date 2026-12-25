import SwiftUI

// Links in a message. The core finds them in the text (links.rs): only http
// and https, and only where the text shows the address they go to. They open
// in the site's own app if it's here, or in the browser.

extension [TextBlock] {
    /// Where the text's links go, in order.
    var links: [URL] {
        flatMap(\.runs).compactMap { $0.link.flatMap { URL(string: $0) } }
    }
}

/// The pages a server has about itself.
enum ServerPage: String {
    case terms, privacy

    func url(on server: String) -> URL? {
        var base = server.trimmingCharacters(in: .whitespacesAndNewlines)
        while base.hasSuffix("/") { base.removeLast() }
        return URL(string: base + "/" + rawValue)
    }

    @MainActor func open(on server: String) {
        if let url = url(on: server) { openOutside(url) }
    }
}

/// A message's text in its bubble, with links that open.
struct MessageWords: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openURL) private var openURL
    let text: String
    let blocks: [TextBlock]
    /// The bubble's: a link is underlined, and as easy to read as the rest.
    let color: Color
    let font: Font

    init(_ text: String, _ blocks: [TextBlock], color: Color, font: Font = .body) {
        (self.text, self.blocks, self.color, self.font) = (text, blocks, color, font)
    }

    var body: some View {
        MessageParts(text: text, blocks: blocks, color: color, font: font)
            .font(font)
            .modifier(HoldsLinks(any: !blocks.links.isEmpty))
            .tint(color)
            .accessibilityElement(children: .ignore)
            .accessibilityAddTraits(.isStaticText)
            .accessibilityLabel(blocks.isEmpty ? text : blocks.spoken(model))
            .accessibilityActions {
                ForEach(Array(blocks.links.enumerated()), id: \.offset) { _, link in
                    Button("Open \(link.host() ?? "the link")") { openURL(link) }
                }
            }
    }
}

// MARK: - Holding a link

/// The link someone is holding, for its actions. An object that stays the
/// same, so the bubbles that can set it aren't drawn again with it.
@MainActor
@Observable
final class LinkInHand {
    var url: URL?

    func hold(_ url: URL) {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        #endif
        self.url = url
    }
}

extension EnvironmentValues {
    /// Nothing where holding a link does nothing of its own.
    @Entry var linkInHand: LinkInHand?
}

/// Marks a link in a text, to find where it's drawn.
@available(iOS 18, macOS 15, *)
struct LinkPlace: TextAttribute {
    let url: URL
}

/// Holding a link in a message's text shows what can be done with it, not
/// with the message. iOS can tell where a link is from 18 on; before that,
/// holding one is like holding the rest of the bubble.
private struct HoldsLinks: ViewModifier {
    @Environment(\.openURL) private var openURL
    @Environment(\.linkInHand) private var hand
    let any: Bool

    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 18, *), any, let hand {
            content.overlayPreferenceValue(Text.LayoutKey.self) { texts in
                GeometryReader { space in
                    // Each line of a link on its own.
                    ForEach(Array(places(texts, in: space).enumerated()), id: \.offset) { _, place in
                        Color.clear
                            .frame(width: place.rect.width, height: place.rect.height)
                            .contentShape(Rectangle())
                            // One gesture for both. As two, on a text the
                            // hold never came: it always counted as a tap.
                            .gesture(LongPressGesture(minimumDuration: 0.43)
                                .onEnded { _ in hand.hold(place.url) }
                                .exclusively(before: TapGesture().onEnded { openURL(place.url) }))
                            .offset(x: place.rect.minX, y: place.rect.minY)
                    }
                }
            }
        } else {
            content
        }
        #else
        content
        #endif
    }

    #if os(iOS)
    @available(iOS 18, *)
    private func places(_ texts: Text.LayoutKey.Value, in space: GeometryProxy) -> [(rect: CGRect, url: URL)] {
        var found: [(rect: CGRect, url: URL)] = []
        for text in texts {
            let origin = space[text.origin]
            for line in text.layout {
                for run in line {
                    guard let link = run[LinkPlace.self] else { continue }
                    found.append((run.typographicBounds.rect.offsetBy(dx: origin.x, dy: origin.y), link.url))
                }
            }
        }
        return found
    }
    #endif
}

extension View {
    /// Holding this shows what can be done with a link it stands for.
    @ViewBuilder
    func holdsLink(_ url: URL?, in hand: LinkInHand?) -> some View {
        #if os(iOS)
        if let url, let hand {
            onLongPressGesture(minimumDuration: 0.43) { hand.hold(url) }
        } else {
            self
        }
        #else
        self
        #endif
    }
}
