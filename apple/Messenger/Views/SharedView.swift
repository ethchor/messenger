import SwiftUI

// What a chat has besides words. The Android app has the same
// (SharedScreen.kt).

extension SharedKind {
    static let all: [SharedKind] = [.media, .files, .links]

    fileprivate var title: String {
        switch self {
        case .media: "Photos"
        case .files: "Files"
        case .links: "Links"
        }
    }

    fileprivate var symbol: String {
        switch self {
        case .media: "photo"
        case .files: "doc"
        case .links: "link"
        }
    }

    fileprivate var nothing: String {
        switch self {
        case .media: "No photos or videos in this chat yet."
        case .files: "No files in this chat yet."
        case .links: "No links in this chat yet."
        }
    }
}

/// One thing that was sent: a picture, a file or a link. A message may have
/// several.
private struct Item: Identifiable {
    let id: String
    let message: MessageView
    var attachment: AttachmentView?
    var link: String?
}

/// What was sent in a month, the latest first.
private struct Month: Identifiable {
    /// When it began.
    let id: Date
    var items: [Item]
}

/// What a chat has of a kind, as far as it's been read.
private struct Things {
    private(set) var months: [Month] = []
    /// The message to read on from, if there's more.
    private(set) var next: String?

    mutating func add(_ page: SharedPage?, _ kind: SharedKind) {
        let messages = page?.messages ?? []
        for message in messages {
            let items = Self.items(of: message, kind)
            guard !items.isEmpty else { continue }
            let month = Calendar.current.dateInterval(of: .month, for: Date(ms: message.sentAtMs))?.start ?? .distantPast
            // They come the latest first. One from a later month is from a
            // device whose clock is wrong: no month comes twice.
            if let last = months.last, month >= last.id {
                months[months.count - 1].items += items
            } else {
                months.append(Month(id: month, items: items))
            }
        }
        next = page?.more == true ? messages.last?.id : nil
    }

    private static func items(of message: MessageView, _ kind: SharedKind) -> [Item] {
        switch kind {
        case .media, .files:
            return message.attachments
                .filter { kind == .media ? $0.isVisual : $0.kind == .file }
                .map { Item(id: "\(message.id)/\($0.position)", message: message, attachment: $0) }
        case .links:
            // Each once.
            var known = Set<String>()
            return message.blocks.flatMap(\.runs).compactMap(\.link)
                .filter { known.insert($0).inserted }
                .map { Item(id: "\(message.id)/\($0)", message: message, link: $0) }
        }
    }
}

/// A chat's photos and videos, files and links, month by month, the latest
/// first, as far as this device has them. Each opens the chat where it was
/// sent.
struct SharedPageView: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    let back: String

    @State private var kind = SharedKind.media
    /// Nothing of a kind until it's been looked for.
    @State private var found: [SharedKind: Things] = [:]

    var body: some View {
        GeometryReader { space in
            ZStack {
                // One that was looked at stays as it was left.
                ForEach(SharedKind.all, id: \.self) { item in
                    if item == kind || found[item] != nil {
                        side(item, top: space.safeAreaInsets.top)
                            .opacity(item == kind ? 1 : 0)
                            .allowsHitTesting(item == kind)
                            .accessibilityHidden(item != kind)
                    }
                }
            }
        }
        .background { Palette.home.ignoresSafeArea() }
        .overlay {
            KindSwitch(kind: $kind)
                .padding(.bottom, KindSwitch.edge)
                .frame(maxHeight: .infinity, alignment: .bottom)
                .ignoresSafeArea(.container, edges: .bottom)
        }
        .task(id: kind) {
            if found[kind] == nil { await read(kind) }
        }
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        .toolbar(.hidden, for: .tabBar)
        .background(PopGesture())
        #else
        .navigationTitle("Photos, files and links")
        #endif
    }

    @ViewBuilder
    private func side(_ kind: SharedKind, top: CGFloat) -> some View {
        let found = self.found[kind]
        if kind == .media, found?.months.isEmpty != true {
            PictureWall(conversationId: conversationId, back: back, found: found, open: open) { await read(kind) }
        } else {
            ThingList(kind: kind, back: back, top: top, found: found, open: open) { await read(kind) }
        }
    }

    private func open(_ message: MessageView) {
        model.go(to: Place(
            conversationId: conversationId,
            thread: message.alsoInChat ? nil : message.threadRoot,
            message: message.id,
            fromPage: true
        ))
    }

    /// The first of a kind, or what comes after those there are.
    private func read(_ kind: SharedKind) async {
        var found = self.found[kind] ?? Things()
        let page = await model.shared(in: conversationId, kind, before: found.next)
        guard !Task.isCancelled else { return }
        found.add(page, kind)
        self.found[kind] = found
    }
}

// MARK: - Photos and videos

/// The pictures from edge to edge. A month begins with a large one, its name
/// across it.
private struct PictureWall: View {
    @Environment(AppModel.self) private var model
    let conversationId: String
    let back: String
    /// Nil until it's been looked for.
    let found: Things?
    let open: (MessageView) -> Void
    let readOn: () async -> Void

    private static let gap: CGFloat = 3
    /// On a large screen.
    private static let tallest: CGFloat = 480

    private struct Row: Identifiable {
        let items: [Item]
        /// The one it's the first of.
        var month: Date?
        var id: String { items[0].id }
    }

    /// The first of each month by itself, the others so many to a row.
    private func rows(_ across: Int) -> [Row] {
        guard let found else { return [] }
        var rows: [Row] = []
        for month in found.months {
            rows.append(Row(items: [month.items[0]], month: month.id))
            for from in stride(from: 1, to: month.items.count, by: across) {
                rows.append(Row(items: Array(month.items[from..<min(from + across, month.items.count)])))
            }
        }
        // The rest of the last one is still to be read.
        if found.next != nil, let last = rows.last, last.month == nil, last.items.count < across { rows.removeLast() }
        return rows
    }

    /// How large the pictures in a row are. One that isn't full takes the
    /// whole width too.
    private func size(in row: Row, _ across: Int, _ width: CGFloat) -> CGSize {
        // As drawn for a screen 390 wide: 372 high, then 195.
        guard row.month == nil else { return CGSize(width: width, height: min(width * 372 / 390, Self.tallest)) }
        let of = { (count: Int) in (width - Self.gap * CGFloat(count - 1)) / CGFloat(count) }
        let each = of(row.items.count)
        return CGSize(width: each, height: min(max(of(across) * 195 / 193.5, each / 2), Self.tallest))
    }

    var body: some View {
        GeometryReader { space in
            let edges = space.safeAreaInsets
            let width = space.size.width + edges.leading + edges.trailing
            let across = max(2, Int((width / 240).rounded()))
            ScrollView {
                LazyVStack(spacing: Self.gap) {
                    ForEach(rows(across)) { row in
                        let size = size(in: row, across, width)
                        HStack(spacing: Self.gap) {
                            ForEach(row.items) { item in
                                if let attachment = item.attachment { picture(item.message, attachment, size) }
                            }
                        }
                        .overlay(alignment: .bottomLeading) {
                            if let month = row.month { MonthTitle(month: month).padding(.leading, edges.leading) }
                        }
                    }
                    if let next = found?.next {
                        Color.clear.frame(height: 1).task(id: next) { await readOn() }
                    }
                }
                .padding(.bottom, KindSwitch.room)
            }
            #if os(iOS)
            .ignoresSafeArea(.container, edges: [.top, .horizontal])
            .overlay {
                let top = PageTop.button(edges.top)
                if found != nil {
                    LinearGradient(colors: [.black.opacity(0.45), .clear], startPoint: .top, endPoint: .bottom)
                        .frame(height: top + 94)
                        .frame(maxHeight: .infinity, alignment: .top)
                        .ignoresSafeArea(.container, edges: [.top, .horizontal])
                        .allowsHitTesting(false)
                }
                RoundBack(back: back, size: 44, glass: true)
                    .padding(.leading, 16)
                    .padding(.top, top - edges.top)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            #endif
        }
    }

    private func picture(_ message: MessageView, _ attachment: AttachmentView, _ size: CGSize) -> some View {
        Button { open(message) } label: {
            WallPicture(conversationId: conversationId, messageId: message.id, attachment: attachment, size: size)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label(message, attachment))
        .accessibilityHint("Opens it in the chat")
    }

    private func label(_ message: MessageView, _ attachment: AttachmentView) -> String {
        let what = attachment.kind == .video ? "Video, \(durationText(milliseconds: attachment.durationMs))," : "Photo"
        return "\(what) from \(message.outgoing ? "you" : model.name(message.sender)), \(listTime(message.sentAtMs, today: model.today))"
    }
}

/// A photo that isn't on this device is fetched once it's seen, as in the
/// chat.
private struct WallPicture: View {
    @Environment(AppModel.self) private var model
    @Environment(\.displayScale) private var scale
    let conversationId: String
    let messageId: String
    let attachment: AttachmentView
    let size: CGSize

    private var ref: AttachmentRef {
        AttachmentRef(conversationId: conversationId, messageId: messageId, position: attachment.position)
    }

    private var here: AttachmentView {
        guard attachment.localPath == nil, let path = model.fetched[ref] else { return attachment }
        var here = attachment
        (here.state, here.path) = (.ready, path)
        return here
    }

    /// Enough for a photo that's 4 to 3, whichever way up. In steps, for the
    /// Mac's window to get larger without loading it again each time.
    private var maxPixel: CGFloat {
        min((max(size.width, size.height) * scale * 4 / 3 / 200).rounded(.up) * 200, 2000)
    }

    var body: some View {
        SmallPicture(attachment: here, messageId: messageId, maxPixel: maxPixel, showsLength: true)
            .frame(width: size.width, height: size.height)
            .onAppear {
                if attachment.kind == .photo, attachment.state == .remote { model.download(ref) }
            }
    }
}

/// A month's name, large, over its first picture. Its year is under it where
/// it would be taken for a later one.
private struct MonthTitle: View {
    @Environment(AppModel.self) private var model
    let month: Date

    private static let size: CGFloat = 76

    var body: some View {
        let words = monthName(month, today: model.today)
        Text(words.name)
            .font(.display(Self.size))
            .tracking(-0.055 * Self.size)
            .shadow(color: .black.opacity(0.35), radius: 12, y: 2)
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .padding(.leading, 18)
            .padding(.trailing, 12)
            .padding(.bottom, 26.5)
            .overlay(alignment: .bottomLeading) {
                if let year = words.year {
                    Text(year)
                        .font(.system(size: 14, weight: .semibold))
                        .opacity(0.92)
                        .shadow(color: .black.opacity(0.5), radius: 3, y: 1)
                        .padding(.leading, 22)
                        .padding(.bottom, 13)
                }
            }
            .foregroundStyle(.white)
            .allowsHitTesting(false)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel([words.name, words.year].compactMap { $0 }.joined(separator: " "))
            .accessibilityAddTraits(.isHeader)
    }
}

// MARK: - Files and links

/// Files or links under the months they were sent in.
private struct ThingList: View {
    @Environment(AppModel.self) private var model
    let kind: SharedKind
    let back: String
    /// How much of the screen's top isn't the page's.
    let top: CGFloat
    /// Nil until it's been looked for.
    let found: Things?
    let open: (MessageView) -> Void
    let readOn: () async -> Void

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let found {
                    ForEach(found.months) { month in
                        let words = monthName(month.id, today: model.today)
                        ListHeading(
                            [words.name, words.year].compactMap { $0 }.joined(separator: " "),
                            isFirst: month.id == found.months.first?.id
                        )
                        ForEach(month.items) { item in
                            Button { open(item.message) } label: { ThingRow(item: item) }
                                .buttonStyle(.plain)
                                .accessibilityElement(children: .combine)
                                .accessibilityHint("Opens it in the chat")
                        }
                    }
                    if found.months.isEmpty { NothingHere(text: kind.nothing) }
                    if let next = found.next {
                        Color.clear.frame(height: 1).task(id: next) { await readOn() }
                    }
                }
            }
            .padding(.bottom, KindSwitch.room)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        #if os(iOS)
        .pageHeader {
            BigHeader(title: kind.title, back: back, size: 44)
                .padding(.horizontal, 16)
                .padding(.top, PageTop.button(top) - top)
        }
        #else
        .contentMargins(.top, 10, for: .scrollContent)
        #endif
    }
}

private struct ThingRow: View {
    @Environment(AppModel.self) private var model
    let item: Item

    private var when: String {
        let day = Date(ms: item.message.sentAtMs).formatted(.dateTime.day().month(.wide))
        return "\(item.message.outgoing ? "You" : model.name(item.message.sender)), \(day)"
    }

    var body: some View {
        HStack(spacing: 13) {
            if let file = item.attachment {
                Image(systemName: "doc")
                    .font(.system(size: 18, weight: .medium))
                    .foregroundStyle(Palette.ink)
                    .frame(width: 42, height: 42)
                    .background(Self.tint(of: file.fileName), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .accessibilityHidden(true)
                words(file.fileName.isEmpty ? "File" : file.fileName, "\(when), \(sizeText(file.size))")
            } else if let link = item.link {
                let preview = item.message.preview
                let known = preview?.url == link ? preview : nil
                let address = Self.address(link)
                SiteTile(site: known?.site ?? linkFromAddress(url: link).site, size: 42)
                if let title = known?.title, !title.isEmpty {
                    words(title, "\(when), \(URL(string: link)?.host() ?? address)")
                } else {
                    words(address, when)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 8)
        .contentShape(Rectangle())
    }

    private func words(_ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(Palette.text)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
            Text(detail)
                .font(.system(size: 13))
                .foregroundStyle(Palette.secondary)
                .lineLimit(1)
        }
    }

    /// Without what every one begins with.
    private static func address(_ link: String) -> String {
        var rest = Substring(link)
        for start in ["https://", "http://", "www."] where rest.lowercased().hasPrefix(start) { rest = rest.dropFirst(start.count) }
        return String(rest.hasSuffix("/") ? rest.dropLast() : rest)
    }

    /// Sheets, documents, pictures and sound can be told apart at a glance.
    private static func tint(of name: String) -> Color {
        switch (name as NSString).pathExtension.lowercased() {
        case "xls", "xlsx", "csv", "numbers", "ods": Palette.tileMint
        case "pdf", "ppt", "pptx", "key", "odp": Palette.tilePeach
        case "jpg", "jpeg", "png", "heic", "gif", "svg", "webp", "mp4", "mov": Palette.tileSky
        case "mp3", "m4a", "wav", "ogg", "flac": Palette.tilePink
        case "zip", "rar", "7z", "tar", "gz", "apk", "dmg": Palette.tileApricot
        default: Palette.tileLavender
        }
    }
}

// MARK: - What lies over them

/// Where the round button is, from the top of the screen: under the status
/// bar, or as far down as it's from the side where there is none.
private enum PageTop {
    static func button(_ safe: CGFloat) -> CGFloat { max(26, safe + 4) }
}

/// Photos, files or links. It floats over them.
private struct KindSwitch: View {
    @Binding var kind: SharedKind
    @Namespace private var pill

    #if os(iOS)
    /// From the screen's lower edge.
    static let edge: CGFloat = 26
    #else
    static let edge: CGFloat = 18
    #endif
    /// What the last of a page needs under it, to come out from behind this.
    static let room: CGFloat = 100

    var body: some View {
        HStack(spacing: 2) {
            ForEach(SharedKind.all, id: \.self) { item in
                let chosen = item == kind
                Button { kind = item } label: {
                    HStack(spacing: 8) {
                        if chosen { Image(systemName: item.symbol).font(.system(size: 14.5, weight: .semibold)).frame(width: 20) }
                        Text(item.title).fixedSize()
                    }
                    .font(.system(size: 15.5, weight: .semibold))
                    .foregroundStyle(chosen ? Palette.ink : Color(rgb: 0xF3F2EE))
                    .padding(.horizontal, 19)
                    .frame(height: 46)
                    .background {
                        if chosen { Capsule().fill(Palette.marigold).matchedGeometryEffect(id: "chosen", in: pill) }
                    }
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(item.title)
                .accessibilityAddTraits(chosen ? .isSelected : [])
            }
        }
        .padding(6)
        .background { DarkGlass(shape: Capsule()) }
        .animation(.spring(duration: 0.42, bounce: 0.3), value: kind)
        .sensoryFeedback(.selection, trigger: kind)
    }
}

/// Dark glass over pictures, the same in both modes, with a shadow around it.
private struct DarkGlass<Outline: InsettableShape>: View {
    let shape: Outline

    var body: some View {
        shape.fill(.ultraThinMaterial)
            .environment(\.colorScheme, .dark)
            .overlay(shape.fill(Color(rgb: 0x26262C).opacity(0.45)))
            .overlay(shape.strokeBorder(.white.opacity(0.22), lineWidth: 0.7))
            .background {
                // Only around it: under the glass it would make that darker.
                shape.shadow(color: .black.opacity(0.45), radius: 17, y: 12)
                    .mask {
                        Rectangle().padding(-70)
                            .overlay(shape.blendMode(.destinationOut))
                            .compositingGroup()
                    }
            }
    }
}
