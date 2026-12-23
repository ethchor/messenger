import ImageIO
import SwiftUI

// What the links in messages lead to, for those who turned link previews on
// (previews.rs in the core): a card with what a page says, or a chip when
// there's only its address to go by. Whoever writes a link makes its card;
// nothing here contacts a site for a message that's only being read. The
// Android app has the same (LinkPreviews.kt).

// MARK: - In a message

/// A site's mark on a tile in its colour.
struct SiteTile: View {
    let site: LinkSite
    var size: CGFloat = 36

    var body: some View {
        let mark = site.mark
        let shape = RoundedRectangle(cornerRadius: size * 0.28, style: .continuous)
        let colors = mark.tile.map { Color(rgb: $0) }
        Canvas { context, canvas in
            let scale = canvas.width / 24
            let transform = CGAffineTransform(scaleX: scale, y: scale)
            func draw(_ stroke: ArtworkStroke, _ color: Color) {
                let path = stroke.path.applying(transform)
                if stroke.kind != .stroke { context.fill(path, with: .color(color)) }
                guard stroke.width > 0 else { return }
                context.stroke(path, with: .color(color), style: StrokeStyle(lineWidth: stroke.width * scale, lineCap: .round, lineJoin: .round))
            }
            for stroke in mark.shapes { draw(stroke, stroke.kind == .knockout ? colors[0] : Color(rgb: mark.ink)) }
            for stroke in mark.cuts { draw(stroke, colors[0]) }
        }
        .frame(width: size, height: size)
        .background(LinearGradient(colors: colors.count > 1 ? colors : [colors[0], colors[0]], startPoint: .bottomLeading, endPoint: .topTrailing), in: shape)
        // Keeps a black tile apart from a dark bubble.
        .overlay(shape.strokeBorder(.white.opacity(0.18), lineWidth: 0.5))
        .accessibilityHidden(true)
    }
}

/// What a message's link leads to, over its words. A tap opens it.
struct LinkPreviewView: View {
    @Environment(\.openURL) private var openURL
    let preview: LinkPreview
    let messageId: String
    let conversationId: String
    /// The bubble's text colour.
    let color: Color

    private static let width = MediaGrid.width
    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: 16, style: .continuous) }

    private var hasPicture: Bool { preview.width > 0 && preview.height > 0 }
    private var ratio: CGFloat { hasPicture ? CGFloat(preview.width) / CGFloat(preview.height) : 1 }
    /// Wide pictures go across the card; others are a square beside the words.
    private var wide: Bool { hasPicture && ratio >= 1.2 && preview.width >= 240 }

    var body: some View {
        Group {
            if preview.fromPage { card } else { chip }
        }
        .background(color.opacity(0.08), in: shape)
        .clipShape(shape)
        .contentShape(shape)
        .onTapGesture(perform: open)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
        .accessibilityAddTraits(.isLink)
        .accessibilityAction { open() }
    }

    private func open() {
        if let url = URL(string: preview.url) { openURL(url) }
    }

    private var spoken: String {
        [preview.siteName, preview.title, preview.description].filter { !$0.isEmpty }.joined(separator: ". ")
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 0) {
            if wide {
                PagePicture(messageId: messageId, conversationId: conversationId)
                    .frame(width: Self.width, height: Self.width / min(ratio, 2.2))
                    .clipped()
                    .overlay { if preview.site == .youTube { PlayBadge() } }
            }
            HStack(alignment: .top, spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        SiteTile(site: preview.site, size: 18)
                        Text(preview.siteName)
                            .font(.caption.weight(.semibold))
                            .opacity(0.75)
                            .lineLimit(1)
                    }
                    .padding(.bottom, 1)
                    Text(preview.title)
                        .font(.subheadline.weight(.semibold))
                        .lineLimit(2)
                    if !preview.description.isEmpty {
                        // A post is what it says; a page is what it's called.
                        Text(preview.description)
                            .font(preview.site == .x ? .subheadline : .footnote)
                            .lineLimit(preview.site == .x ? 8 : 3)
                            .opacity(preview.site == .x ? 1 : 0.8)
                    }
                }
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
                if hasPicture && !wide {
                    PagePicture(messageId: messageId, conversationId: conversationId)
                        .frame(width: 60, height: 60)
                        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                }
            }
            .padding(10)
        }
        .frame(width: Self.width, alignment: .leading)
    }

    private var chip: some View {
        HStack(spacing: 10) {
            SiteTile(site: preview.site)
            VStack(alignment: .leading, spacing: 1) {
                Text(preview.title.isEmpty ? preview.siteName : preview.title)
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(1)
                if !preview.title.isEmpty {
                    Text(preview.siteName)
                        .font(.caption)
                        .opacity(0.75)
                        .lineLimit(1)
                }
            }
            Image(systemName: "arrow.up.right")
                .font(.caption.weight(.bold))
                .opacity(0.55)
        }
        .padding(.leading, 8)
        .padding(.trailing, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: Self.width, alignment: .leading)
        .fixedSize(horizontal: true, vertical: true)
    }
}

/// On a video's picture.
private struct PlayBadge: View {
    var body: some View {
        Image(systemName: "play.fill")
            .font(.system(size: 17))
            .foregroundStyle(.white)
            .frame(width: 52, height: 36)
            .background(Color(rgb: 0xFF0033), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .shadow(color: .black.opacity(0.25), radius: 6, y: 2)
    }
}

/// The picture that came with a link, once it's decoded.
private struct PagePicture: View {
    @Environment(AppModel.self) private var model
    let messageId: String
    let conversationId: String
    @State private var image: CGImage?

    var body: some View {
        Group {
            if let image = image ?? ImageCache.linkPicture(messageId) {
                Image(decorative: image, scale: 1)
                    .resizable()
                    .scaledToFill()
            } else {
                Color.primary.opacity(0.08)
            }
        }
        .task(id: messageId) {
            guard ImageCache.linkPicture(messageId) == nil else { return }
            guard let data = await model.previewPicture(of: messageId, in: conversationId) else { return }
            image = await ImageCache.linkPicture(data, for: messageId)
        }
    }
}

extension ImageCache {
    static func linkPicture(_ messageId: String) -> CGImage? {
        cached(path: "link#\(messageId)", maxPixel: 0)
    }

    static func linkPicture(_ data: Data, for messageId: String) async -> CGImage? {
        let image = await Task.detached(priority: .userInitiated) {
            CGImageSourceCreateWithData(data as CFData, nil).flatMap { MediaPreparation.downscaled($0, maxSide: 900) }
        }.value
        if let image { keep(image, path: "link#\(messageId)", maxPixel: 0) }
        return image
    }
}

// MARK: - While writing

/// The link being written, and what it leads to. It's read once it looks
/// finished, one at a time, and sending never waits for it.
@MainActor
@Observable
final class LinkTyping {
    struct Page {
        let preview: LinkPreview
        /// What goes along: a small JPEG.
        let picture: Data?
        let image: CGImage?
    }

    /// The link shown over the box, by its address alone while it's read.
    private(set) var link: LinkPreview?
    private(set) var page: Page?

    /// The one in the text now, shown or not yet.
    @ObservationIgnored private var url: String?
    /// Sent without a preview: the writer closed it.
    @ObservationIgnored private var closed: Set<String> = []
    @ObservationIgnored private var reading: Task<Void, Never>?

    /// Without `read`, a link that's new to the text isn't read.
    func textChanged(from old: String, to new: String, read: ((String) async -> LinkDraft?)?) {
        let next = linkToPreview(text: new).flatMap { closed.contains($0) ? nil : $0 }
        guard next != url else { return }
        stop()
        guard let next, let read else { return }
        url = next
        // Pasted, or something was written after it: it's finished. Otherwise
        // more of it may be on the way.
        let finished = new.count - old.count > 1 || new.last?.isWhitespace == true
        reading = Task { [weak self] in
            if !finished { try? await Task.sleep(for: .milliseconds(800)) }
            guard !Task.isCancelled else { return }
            self?.link = linkFromAddress(url: next)
            let draft = await read(next)
            var page: Page?
            if let draft, draft.preview.fromPage {
                let bars = draft.preview.site == .youTube
                let picture = await Task.detached(priority: .userInitiated) {
                    draft.picture.flatMap { MediaPreparation.linkPicture($0, withoutBars: bars) }
                }.value
                page = Page(preview: draft.preview, picture: picture?.jpeg, image: picture?.image)
            }
            guard !Task.isCancelled, let self else { return }
            // A page that says nothing has nothing to send along.
            if page == nil { self.link = nil }
            self.page = page
        }
    }

    /// The writer doesn't want it: this link goes without.
    func close() {
        if let url { closed.insert(url) }
        stop()
    }

    /// What goes with the message, if it was read in time.
    func take(for text: String) -> NewPreview? {
        defer { clear() }
        guard let page, linkToPreview(text: text) == page.preview.url else { return nil }
        return NewPreview(url: page.preview.url, title: page.preview.title, description: page.preview.description, picture: page.picture)
    }

    func clear() {
        stop()
        closed = []
    }

    private func stop() {
        reading?.cancel()
        reading = nil
        url = nil
        if link != nil { link = nil }
        if page != nil { page = nil }
    }
}

/// Over the box while a link is written: what will go along with it.
struct LinkTypingBar: View {
    let typing: LinkTyping

    var body: some View {
        if let link = typing.page?.preview ?? typing.link {
            HStack(spacing: 10) {
                if let image = typing.page?.image {
                    Image(decorative: image, scale: 1)
                        .resizable()
                        .scaledToFill()
                        .frame(width: 44, height: 44)
                        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                } else {
                    SiteTile(site: link.site)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(typing.page == nil ? "Reading the link…" : link.title)
                        .font(.caption.bold())
                        .lineLimit(1)
                    Text(link.siteName)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 4)
                if typing.page == nil { ProgressView().controlSize(.small) }
                Button { typing.close() } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Send without a preview")
            }
            .padding(.vertical, 8)
            .padding(.horizontal, 12)
            .background(Color.incomingBubble, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .transition(.opacity)
        }
    }
}
