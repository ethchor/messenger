import SwiftUI

// What scrolls goes up under a page's header blurred, more and more towards
// the top, as in WhatsApp. It's Apple's own soft edge, so it's the same on
// every page, whether the header is Apple's bar or ours. Before iOS 26 there
// is none: a material and the page's colour stand in (`HeaderFade`).

extension View {
    /// The page's own header, over what scrolls in it. It keeps `gap` free
    /// under it, so the page itself starts without one. The blur needs that:
    /// it thins out over it as under Apple's bar, and it's only gone, with the
    /// page at its top, if nothing of the page is in there.
    @ViewBuilder
    func pageHeader<Header: View>(gap: CGFloat = 16, @ViewBuilder _ header: () -> Header) -> some View {
        let header = header().padding(.bottom, gap)
        #if os(iOS)
        if #available(iOS 26, *) {
            safeAreaBar(edge: .top, spacing: 0) {
                header
                    // Apple's blur goes by the lowest words or picture in the
                    // header, so a letter nobody sees takes it further down.
                    .overlay(alignment: .bottom) {
                        Text("x").font(.system(size: 4)).foregroundStyle(.clear).accessibilityHidden(true)
                    }
            }
            .softEdge()
        } else {
            safeAreaInset(edge: .top, spacing: 0) { header.background { HeaderFade() } }
        }
        #else
        safeAreaInset(edge: .top, spacing: 0) { header.background { HeaderFade() } }
        #endif
    }

    /// For a page under Apple's bar. A sheet has to ask for it too: it doesn't
    /// get it from the page it's over, and would end the blur in a line.
    @ViewBuilder
    func softEdge() -> some View {
        #if os(iOS)
        if #available(iOS 26, *) { scrollEdgeEffectStyle(.soft, for: .top) } else { self }
        #else
        self
        #endif
    }

    /// Something under Apple's bar that stays there: the blur goes on behind it.
    @ViewBuilder
    func underBar<Notice: View>(@ViewBuilder _ notice: () -> Notice) -> some View {
        #if os(iOS)
        if #available(iOS 26, *) {
            safeAreaBar(edge: .top, spacing: 0, content: notice)
        } else {
            safeAreaInset(edge: .top, spacing: 0, content: notice)
        }
        #else
        safeAreaInset(edge: .top, spacing: 0, content: notice)
        #endif
    }

    /// The header of the map, which doesn't scroll. Apple's blur only comes
    /// with what does, so the header goes on an empty page over the map that
    /// is scrolled and lets taps through; the map only keeps the room. (With a
    /// header or Apple's bar on the map itself, it adds a band that ends in a
    /// line.)
    func mapHeader<Header: View>(@ViewBuilder _ header: () -> Header) -> some View {
        let header = header()
        // The room goes on to where the blur ends: the map puts its own
        // buttons at the top of what's left, and they'd be blurred with it.
        return safeAreaInset(edge: .top, spacing: 0) { header.hidden().padding(.bottom, 48) }
            .overlay {
                ScrollView { Color.clear.frame(height: 10_000) }
                    .defaultScrollAnchor(.center)
                    .scrollDisabled(true)
                    .scrollIndicators(.hidden)
                    .allowsHitTesting(false)
                    // Further down than elsewhere: the names on a map are
                    // sharper than what's on a page.
                    .pageHeader(gap: 30) { header }
            }
    }
}

/// Behind a header where Apple has no soft edge: the page blurred, and its
/// colour over that, both thinning out downwards.
private struct HeaderFade: View {
    var body: some View {
        Rectangle()
            .fill(.ultraThinMaterial)
            .mask { LinearGradient(colors: [.black, .black, .clear], startPoint: .top, endPoint: .bottom) }
            .overlay {
                LinearGradient(colors: [0.7, 0.4, 0].map { Palette.home.opacity($0) }, startPoint: .top, endPoint: .bottom)
            }
            .padding(.bottom, -10)
            .ignoresSafeArea()
            .allowsHitTesting(false)
    }
}
