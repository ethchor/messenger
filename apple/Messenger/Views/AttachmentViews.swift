import AVFoundation
import ImageIO
import SwiftUI

/// A file in a message, for fetching it and showing that it's on its way.
struct AttachmentRef: Hashable {
    let conversationId: String
    let messageId: String
    let position: UInt32
}

extension AttachmentView {
    var isVisual: Bool { kind == .photo || kind == .video }

    /// Here to show or play: ours, or theirs once fetched.
    var localPath: String? {
        state == .ready || state == .uploading ? path : nil
    }
}

extension MessageView {
    /// The text, or what was sent when there's none: "Photo", "Voice message"…
    /// (the same words the core uses in the chat list).
    var previewText: String {
        guard text.isEmpty, let first = attachments.first else { return textInShort }
        let n = attachments.count
        guard attachments.allSatisfy({ $0.kind == first.kind }) else { return "\(n) attachments" }
        switch first.kind {
        case .photo: return n == 1 ? "Photo" : "\(n) photos"
        case .video: return n == 1 ? "Video" : "\(n) videos"
        case .voice: return n == 1 ? "Voice message" : "\(n) voice messages"
        case .file: return n == 1 ? (first.fileName.isEmpty ? "File" : first.fileName) : "\(n) files"
        }
    }
}

/// "0:42", or "1:02:03" for the long ones.
func durationText(seconds: TimeInterval) -> String {
    let total = Int(seconds.rounded())
    let (hours, minutes, rest) = (total / 3600, total / 60 % 60, total % 60)
    return hours > 0
        ? String(format: "%d:%02d:%02d", hours, minutes, rest)
        : String(format: "%d:%02d", minutes, rest)
}

func durationText(milliseconds: UInt32) -> String {
    durationText(seconds: TimeInterval(milliseconds) / 1000)
}

func sizeText(_ bytes: UInt64) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
}

// MARK: - Pictures

/// Pictures decoded from files on this device, made only as big as they're
/// shown, and kept a while so scrolling back doesn't decode them again.
enum ImageCache {
    private static let cache: NSCache<NSString, CGImage> = {
        let cache = NSCache<NSString, CGImage>()
        cache.totalCostLimit = 96 * 1024 * 1024
        return cache
    }()

    private static func cacheKey(_ path: String, _ maxPixel: CGFloat) -> NSString {
        "\(path)#\(Int(maxPixel))" as NSString
    }

    static func cached(path: String, maxPixel: CGFloat) -> CGImage? {
        cache.object(forKey: cacheKey(path, maxPixel))
    }

    static func keep(_ image: CGImage, path: String, maxPixel: CGFloat) {
        cache.setObject(image, forKey: cacheKey(path, maxPixel), cost: image.bytesPerRow * image.height)
    }

    /// The picture in a photo, or a video's first frame.
    static func image(path: String, video: Bool, maxPixel: CGFloat) async -> CGImage? {
        let key = cacheKey(path, maxPixel)
        if let hit = cache.object(forKey: key) { return hit }
        let url = URL(fileURLWithPath: path)
        let image: CGImage?
        if video {
            image = await MediaPreparation.firstFrame(of: AVURLAsset(url: url), maxSide: maxPixel)
        } else {
            image = await Task.detached(priority: .userInitiated) {
                CGImageSourceCreateWithURL(url as CFURL, nil).flatMap { MediaPreparation.downscaled($0, maxSide: maxPixel) }
            }.value
        }
        if let image {
            cache.setObject(image, forKey: key, cost: image.bytesPerRow * image.height)
        }
        return image
    }

    /// A thumbnail that came inside a message. They're tiny, so this is quick.
    static func thumbnail(_ data: Data, key: String) -> CGImage? {
        let thumbnailKey = "thumbnail#\(key)" as NSString
        if let hit = cache.object(forKey: thumbnailKey) { return hit }
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return nil }
        cache.setObject(image, forKey: thumbnailKey, cost: image.bytesPerRow * image.height)
        return image
    }
}

/// A photo or video frame from a file on this device, filling its frame.
/// Until it's decoded, the message's thumbnail shows, blurred.
struct LocalImage: View {
    let path: String
    var isVideo = false
    let maxPixel: CGFloat
    var placeholder: CGImage?
    @State private var image: CGImage?

    var body: some View {
        Group {
            if let image = image ?? ImageCache.cached(path: path, maxPixel: maxPixel) {
                Image(decorative: image, scale: 1)
                    .resizable()
                    .scaledToFill()
            } else if let placeholder {
                BlurredThumbnail(image: placeholder)
            } else {
                Color.primary.opacity(0.08)
            }
        }
        .task(id: path) {
            image = await ImageCache.image(path: path, video: isVideo, maxPixel: maxPixel)
        }
    }
}

/// A message's tiny thumbnail, blurred so its few pixels don't show.
struct BlurredThumbnail: View {
    let image: CGImage

    var body: some View {
        Image(decorative: image, scale: 1)
            .resizable()
            .scaledToFill()
            .blur(radius: 10, opaque: true)
    }
}

// MARK: - Photos and videos

/// A message's photos and videos: one large; two side by side; three or
/// more in two columns, with "+N" on the fourth when there are more.
struct MediaGrid: View {
    let items: [AttachmentView]
    let conversationId: String
    let messageId: String
    let onOpen: (AttachmentView) -> Void

    #if os(macOS)
    static let width: CGFloat = 280
    #else
    static let width: CGFloat = 240
    #endif
    /// The bubble's column for text and other files; the grid reaches 9 pt
    /// past it on either side, nearly to the bubble's edge.
    static let columnWidth = width - 18
    private static let corner: CGFloat = 14
    private let gap: CGFloat = 2

    /// A picture on its own.
    static var outline: MessageOutline {
        MessageOutline(corners: RectangleCornerRadii(topLeading: corner, bottomLeading: corner, bottomTrailing: corner, topTrailing: corner))
    }

    var body: some View {
        let width = Self.width
        let half = (width - gap) / 2
        Group {
            switch items.count {
            case 0:
                EmptyView()
            case 1:
                tile(0, maxPixel: 1000)
                    .frame(width: width, height: singleHeight(items[0], width: width))
                    .clipShape(RoundedRectangle(cornerRadius: Self.corner, style: .continuous))
            default:
                // Two or more sent together: an album, a stack of cards.
                AlbumStack(items: items, conversationId: conversationId, messageId: messageId, onOpen: onOpen)
            }
        }
    }

    /// Tall pictures stay taller than wide ones, within reason.
    private func singleHeight(_ item: AttachmentView, width: CGFloat) -> CGFloat {
        guard item.width > 0, item.height > 0 else { return width * 0.75 }
        let height = width * CGFloat(item.height) / CGFloat(item.width)
        return min(max(height, width * 0.5), width * 1.35)
    }

    private func tile(_ index: Int, maxPixel: CGFloat = 600, more: Int = 0) -> some View {
        let item = items[index]
        return MediaTile(
            attachment: item,
            ref: AttachmentRef(conversationId: conversationId, messageId: messageId, position: item.position),
            maxPixel: maxPixel,
            more: more,
            onOpen: { onOpen(item) }
        )
    }
}

/// An album, as designed: upright cards stacked, the next two peeking above
/// (each 14 pt higher, 6% smaller and darker). Swipe past 50 pt to flip;
/// tap the top card to open it. Arrow keys flip too.
struct AlbumStack: View {
    let items: [AttachmentView]
    let conversationId: String
    let messageId: String
    let onOpen: (AttachmentView) -> Void
    @State private var top = 0
    @State private var drag: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    fileprivate static let size = CGSize(width: 214, height: 262)
    private static let corner: CGFloat = 22
    /// How far each card behind peeks over the one before it.
    private static let peek: CGFloat = 14
    /// The top one rises a little when it's pulled aside.
    private static let rise: CGFloat = 10

    private static func peeks(_ count: Int) -> CGFloat { peek * CGFloat(min(count - 1, 2)) }

    /// The cards, with what peeks over them.
    static let outline = MessageOutline(
        corners: RectangleCornerRadii(topLeading: corner, bottomLeading: corner, bottomTrailing: corner, topTrailing: corner),
        free: EdgeInsets(top: rise, leading: 0, bottom: 0, trailing: 0)
    )
    private var flipSpring: Animation {
        reduceMotion ? .easeOut(duration: 0.01) : .timingCurve(0.3, 1.3, 0.5, 1, duration: 0.42)
    }

    var body: some View {
        let count = items.count
        ZStack(alignment: .bottom) {
            ForEach(Array(items.enumerated()).reversed(), id: \.offset) { index, item in
                let depth = (index - top + count) % count
                if depth <= 2 {
                    card(item, index: index, depth: depth)
                        .zIndex(Double(10 - depth))
                }
            }
        }
        .frame(width: Self.size.width, height: Self.size.height + Self.peeks(count) + Self.rise, alignment: .bottom)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 6)
                .onChanged { drag = $0.translation.width }
                .onEnded { value in
                    let dx = value.translation.width
                    withAnimation(flipSpring) {
                        if dx < -50 { top = (top + 1) % count } else if dx > 50 { top = (top - 1 + count) % count }
                        drag = 0
                    }
                }
        )
        .focusable()
        .onKeyPress(.leftArrow) { withAnimation(flipSpring) { top = (top - 1 + count) % count }; return .handled }
        .onKeyPress(.rightArrow) { withAnimation(flipSpring) { top = (top + 1) % count }; return .handled }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Album, \(count) items. Showing \(top + 1)")
        .accessibilityHint("Swipe to flip, double-tap to open")
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { onOpen(items[top]) }
        .accessibilityAdjustableAction { direction in
            withAnimation(flipSpring) {
                if direction == .increment { top = (top + 1) % count } else { top = (top - 1 + count) % count }
            }
        }
    }

    private func card(_ item: AttachmentView, index: Int, depth: Int) -> some View {
        let isTop = depth == 0
        return MediaTile(
            attachment: item,
            ref: AttachmentRef(conversationId: conversationId, messageId: messageId, position: item.position),
            maxPixel: 700,
            onOpen: { onOpen(item) }
        )
        .allowsHitTesting(isTop)
        .frame(width: Self.size.width, height: Self.size.height)
        .overlay { Color.black.opacity(isTop ? 0 : min(0.45, 0.18 * Double(depth))).allowsHitTesting(false) }
        .overlay(alignment: .topTrailing) {
            if isTop {
                Text("\(index + 1) / \(items.count)")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 9)
                    .frame(height: 24)
                    .background(.black.opacity(0.5), in: Capsule())
                    .padding(10)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Self.corner, style: .continuous))
        .shadow(color: .black.opacity(0.35), radius: 12, y: 10)
        .scaleEffect(1 - 0.06 * CGFloat(depth), anchor: .top)
        .offset(x: isTop ? drag : 0, y: isTop ? -abs(drag) * 0.06 : -Self.peek * CGFloat(depth))
    }
}

/// From what was written with an album up to its cards, as if drawn by hand.
/// Beside a few words it goes up under the cards; with more it goes round
/// their side, from beside the bubble or from the top of a wide one.
/// It's drawn past the bubble's own bounds.
struct AlbumArrow: Shape {
    /// Between the cards and the bubble.
    static let gap: CGFloat = 16
    let outgoing: Bool

    func path(in rect: CGRect) -> Path {
        let (width, cards) = (rect.width, AlbumStack.size.width)
        let middle = min(rect.height * 0.58, 31)
        // From the edge that the cards and the bubble share, and from the bubble's top.
        func at(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: outgoing ? rect.maxX - x : rect.minX + x, y: rect.minY + y)
        }
        var path = Path()
        if width <= cards - 84 {
            let foot = width + 20
            let tip = min(width + 72, cards - 26)
            let run = tip - foot
            path.move(to: at(foot, middle))
            path.addCurve(to: at(tip, -5), control1: at(foot + 0.65 * run, middle + 3), control2: at(foot + 1.04 * run, middle - 11))
            path.addLines([at(tip + 9, 3), at(tip, -7), at(tip - 10, 2)])
            return path
        }
        let side: CGFloat
        if width < cards + 36 {
            side = -48
            let foot = width + 12
            path.move(to: at(foot, middle))
            path.addCurve(
                to: at(cards + 12, side),
                control1: at(foot + max(20, (cards + 36 - width) / 2), middle + 4), control2: at(max(cards + 52, width + 34), side + 4)
            )
        } else {
            side = -62
            path.move(to: at(cards + 32, -8))
            path.addCurve(to: at(cards + 12, side), control1: at(cards + 42, -36), control2: at(cards + 36, side + 4))
        }
        path.addLines([at(cards + 20, side - 10), at(cards + 9, side), at(cards + 20, side + 9)])
        return path
    }
}

/// One photo or video in a grid, with what's going on with it: on its way
/// up or down, waiting for a tap, or gone.
struct MediaTile: View {
    @Environment(AppModel.self) private var model
    let attachment: AttachmentView
    let ref: AttachmentRef
    let maxPixel: CGFloat
    /// Pictures beyond this one that the grid has no room for.
    var more = 0
    let onOpen: () -> Void

    private var thumbnail: CGImage? {
        attachment.thumbnail.flatMap { ImageCache.thumbnail($0, key: "\(ref.messageId)/\(ref.position)") }
    }

    private var fetching: Bool { model.fetching.contains(ref) }

    var body: some View {
        Color.primary.opacity(0.08)
            .overlay { picture }
            .overlay { status }
            .overlay(alignment: .bottomLeading) { badge }
            .overlay {
                if more > 0 {
                    ZStack {
                        Color.black.opacity(0.45)
                        Text("+\(more)")
                            .font(.title2.weight(.semibold))
                            .foregroundStyle(.white)
                    }
                }
            }
            .clipped()
            .contentShape(Rectangle())
            .onTapGesture(perform: tap)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(accessibilityText)
            .accessibilityAddTraits(.isButton)
    }

    @ViewBuilder
    private var picture: some View {
        if let path = attachment.localPath {
            LocalImage(path: path, isVideo: attachment.kind == .video, maxPixel: maxPixel, placeholder: thumbnail)
        } else if let thumbnail {
            BlurredThumbnail(image: thumbnail)
        } else {
            Image(systemName: attachment.kind == .video ? "film" : "photo")
                .font(.title2)
                .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private var status: some View {
        switch attachment.state {
        case .remote:
            if fetching {
                ProgressView()
                    .tint(.white)
                    .padding(10)
                    .background(.black.opacity(0.45), in: Circle())
            } else {
                Label(sizeText(attachment.size), systemImage: "arrow.down")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 6)
                    .background(.black.opacity(0.45), in: Capsule())
            }
        case .failed:
            Label(attachment.error ?? "This file can't be fetched.", systemImage: "exclamationmark.triangle")
                .font(.caption2)
                .multilineTextAlignment(.center)
                .foregroundStyle(.white)
                .padding(8)
                .background(.black.opacity(0.5), in: RoundedRectangle(cornerRadius: 10))
                .padding(8)
        case .uploading:
            ProgressView()
                .controlSize(.small)
                .tint(.white)
                .padding(8)
                .background(.black.opacity(0.35), in: Circle())
        case .ready:
            if attachment.kind == .video {
                Image(systemName: "play.fill")
                    .font(.title3)
                    .foregroundStyle(.white)
                    .padding(14)
                    .background(.black.opacity(0.45), in: Circle())
            }
        }
    }

    @ViewBuilder
    private var badge: some View {
        if attachment.kind == .video || attachment.contentType == "image/gif" {
            HStack(spacing: 3) {
                if attachment.kind == .video {
                    Image(systemName: "video.fill")
                    if attachment.durationMs > 0 { Text(durationText(milliseconds: attachment.durationMs)) }
                } else {
                    Text("GIF")
                }
            }
            .font(.caption2.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            .background(.black.opacity(0.45), in: Capsule())
            .padding(6)
        }
    }

    private func tap() {
        switch attachment.state {
        case .ready, .uploading: onOpen()
        case .remote: model.download(ref, first: true)
        case .failed: break
        }
    }

    private var accessibilityText: String {
        let what = attachment.kind == .video ? "Video" : "Photo"
        switch attachment.state {
        case .remote: return fetching ? "\(what), downloading" : "\(what), \(sizeText(attachment.size)), download"
        case .failed: return "\(what): \(attachment.error ?? "can't be fetched")"
        case .uploading: return "\(what), sending"
        case .ready: return more > 0 ? "\(what), and \(more) more" : what
        }
    }
}

// MARK: - Voice messages

/// A voice message: play or pause, the waveform with how much has played
/// (tap it to jump), and its length.
struct VoiceNoteRow: View {
    @Environment(AppModel.self) private var model
    let attachment: AttachmentView
    let ref: AttachmentRef
    let outgoing: Bool

    private var player: VoicePlayer { .shared }
    private var fetching: Bool { model.fetching.contains(ref) }

    private var isCurrent: Bool {
        attachment.localPath != nil && player.path == attachment.localPath
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 10) {
                button
                GeometryReader { geometry in
                    Waveform(levels: attachment.waveform, progress: isCurrent ? player.progress : 0)
                        .contentShape(Rectangle())
                        .onTapGesture { location in
                            guard let path = attachment.localPath else { return }
                            if !isCurrent { player.toggle(path) }
                            player.seek(path, to: location.x / max(1, geometry.size.width))
                        }
                }
                .frame(height: 28)
                .accessibilityHidden(true)
                Text(durationText(seconds: isCurrent ? player.currentTime : TimeInterval(attachment.durationMs) / 1000))
                    .font(.caption.monospacedDigit())
                    .opacity(0.8)
            }
            if attachment.state == .failed {
                Text(attachment.error ?? "This voice message can't be fetched.")
                    .font(.caption2)
                    .opacity(0.8)
            }
        }
        .frame(width: MediaGrid.columnWidth)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var button: some View {
        if let path = attachment.localPath {
            Button { player.toggle(path) } label: {
                Image(systemName: isCurrent && player.isPlaying ? "pause.circle.fill" : "play.circle.fill")
                    .font(.system(size: 32))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(isCurrent && player.isPlaying ? "Pause voice message" : "Play voice message")
        } else if attachment.state == .failed {
            Image(systemName: "exclamationmark.circle")
                .font(.system(size: 28))
                .frame(width: 32)
        } else if fetching {
            ProgressView()
                .frame(width: 32, height: 32)
        } else {
            Button { model.download(ref, first: true) } label: {
                Image(systemName: "arrow.down.circle.fill")
                    .font(.system(size: 32))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Download voice message")
        }
    }
}

/// Loudness over time as bars; the part already played is solid.
struct Waveform: View {
    let levels: Data
    var progress: Double = 0

    var body: some View {
        Canvas { context, size in
            let bar: CGFloat = 2.5
            let gap: CGFloat = 2
            let count = max(1, Int((size.width + gap) / (bar + gap)))
            var faded = context
            faded.opacity = 0.4
            for (index, level) in Self.bars(levels, count: count).enumerated() {
                let height = max(3, level * size.height)
                let rect = CGRect(x: CGFloat(index) * (bar + gap), y: (size.height - height) / 2, width: bar, height: height)
                let played = (Double(index) + 0.5) / Double(count) <= progress
                (played ? context : faded).fill(Path(roundedRect: rect, cornerRadius: bar / 2), with: .foreground)
            }
        }
    }

    /// `count` bars from the levels, 0 to 1, each the loudest of its stretch.
    static func bars(_ levels: Data, count: Int) -> [CGFloat] {
        let values = Array(levels)
        guard !values.isEmpty else { return Array(repeating: 0.1, count: count) }
        return (0..<count).map { index in
            let start = index * values.count / count
            let end = max(start + 1, (index + 1) * values.count / count)
            let loudest = values[start..<min(end, values.count)].max() ?? 0
            return CGFloat(loudest) / 255
        }
    }
}

// MARK: - Files

/// A document: its icon, name and size, and whether it's here yet. Tapping
/// opens it, or fetches it first.
struct FileRow: View {
    @Environment(AppModel.self) private var model
    let attachment: AttachmentView
    let ref: AttachmentRef
    let outgoing: Bool
    let onOpen: () -> Void

    private var fetching: Bool { model.fetching.contains(ref) }

    var body: some View {
        Button(action: tap) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8)
                        .fill(outgoing ? Color.white.opacity(0.18) : Color.primary.opacity(0.08))
                    if fetching {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: icon)
                            .font(.title3)
                    }
                }
                .frame(width: 40, height: 40)
                VStack(alignment: .leading, spacing: 2) {
                    Text(attachment.fileName.isEmpty ? "File" : attachment.fileName)
                        .font(.subheadline.weight(.medium))
                        .lineLimit(2)
                        .truncationMode(.middle)
                    Text(detail)
                        .font(.caption)
                        .opacity(0.75)
                        .lineLimit(2)
                }
                Spacer(minLength: 0)
            }
            .frame(width: MediaGrid.columnWidth, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(attachment.state == .failed)
    }

    private var detail: String {
        switch attachment.state {
        case .remote: fetching ? "Downloading…" : "\(sizeText(attachment.size)) · Download"
        case .failed: attachment.error ?? "This file can't be fetched."
        case .uploading: "\(sizeText(attachment.size)) · Sending…"
        case .ready: sizeText(attachment.size)
        }
    }

    private var icon: String {
        let type = attachment.contentType
        if type == "application/pdf" { return "doc.richtext" }
        if type.hasPrefix("image/") { return "photo" }
        if type.hasPrefix("video/") { return "film" }
        if type.hasPrefix("audio/") { return "waveform" }
        if type.hasPrefix("text/") { return "doc.text" }
        if type.contains("zip") || type.contains("compressed") { return "doc.zipper" }
        return "doc"
    }

    private func tap() {
        switch attachment.state {
        case .ready, .uploading: onOpen()
        case .remote: model.download(ref, first: true)
        case .failed: break
        }
    }
}
