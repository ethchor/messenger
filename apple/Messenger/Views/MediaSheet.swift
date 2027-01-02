#if os(iOS)
import AVFoundation
import Photos
import PhotosUI
import SwiftUI

/// What there is to add, the camera, or the newest photos and videos, in a
/// card at the bottom of the screen: where the keyboard would be, with the
/// composer right above it. Pulled down, it goes. Dragged up, it grows to the
/// whole screen. Android's MediaSheet.kt is the same.
struct MediaSheet: View {
    /// What it shows; nil closes it.
    @Binding var side: MediaSide?
    /// The chat, for sharing a live location from here. Nil elsewhere.
    var conversationId: String?
    /// How many more files fit.
    let free: Int
    /// Which of the phone's photos are picked, in order.
    let picked: [String]
    /// Tapped: in if it wasn't, out if it was.
    let onPicked: (PHAsset) -> Void
    let onTaken: (PendingCapture.Source) -> Void
    var onFiles: (([URL]) -> Void)?
    /// A poll was made. Nil where there are none.
    var onPoll: ((NewPoll) -> Void)?
    /// The × over the camera and the photos. Without it, that only closes the
    /// card.
    var onClose: (() -> Void)?
    /// Goes on with what's picked. Nil where it's in the message at once.
    var onNext: (() -> Void)?
    /// Where the card starts, in the window.
    var onMoved: ((CGFloat) -> Void)?
    /// The composer is right above, and its button the way back to the text.
    var isUnderComposer = false

    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    @State private var camera = SnapCamera()
    @State private var recents = RecentMedia()
    @State private var size = Self.small
    /// What it showed last, while it goes away.
    @State private var last = MediaSide.camera
    /// It asks for how long to share a location.
    @State private var choosingTime = false
    @State private var choosingFiles = false
    @State private var makingPoll = false
    @State private var addingExpense = false
    /// Apple's own picker, with its albums and search.
    @State private var searching = false
    @State private var results: [PhotosPickerItem] = []
    @State private var problem: String?
    @State private var focused: CGPoint?
    @State private var shots = 0

    /// About as tall as the keyboard.
    static let small = PresentationDetent.fraction(0.42)

    private var inCall: Bool { model.calls.ongoing != nil }
    /// A call shows us with it.
    private var callHasCamera: Bool { model.calls.ongoing?.camera == true }
    private var recording: Bool { camera.recordingSince != nil }
    private var shown: MediaSide { side ?? last }
    /// What there is to add covers the composer.
    private var needsClose: Bool { choosingTime || !isUnderComposer }

    var body: some View {
        Group {
            switch shown {
            case .choices: choicesSide
            case .camera: cameraSide.environment(\.colorScheme, .dark)
            case .photos: photosSide
            }
        }
        .overlay(alignment: .top) {
            Capsule()
                .fill(shown == .choices || noPhotosToShow ? Palette.secondary.opacity(0.45) : .white.opacity(0.95))
                .shadow(color: .black.opacity(shown == .photos && !noPhotosToShow ? 0.35 : 0), radius: 3)
                .frame(width: 44, height: 5)
                .padding(.top, 7)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .overlay {
            // Recent photos aren't for the app switcher.
            if lock.hideContent, scenePhase != .active { Palette.surface.ignoresSafeArea() }
        }
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { onMoved?($0) }
        .presentationDetents([Self.small, .large], selection: $size)
        .presentationDragIndicator(.hidden)
        .presentationBackground(shown == .camera ? .black : Palette.surface)
        .presentationContentInteraction(.resizes)
        .interactiveDismissDisabled(recording)
        .sensoryFeedback(.impact(weight: .medium), trigger: shots)
        .task(id: wantsCamera) {
            if wantsCamera { await camera.open() } else { camera.close() }
        }
        .onAppear(perform: listen)
        .onChange(of: side, initial: true) { _, side in if let side { last = side } }
        .onDisappear {
            camera.close()
            recents.close()
        }
        .onChange(of: lock.locked) { _, locked in if locked { side = nil } }
    }

    private var wantsCamera: Bool { side == .camera && !callHasCamera }

    private func listen() {
        camera.onPhoto = { taken(.photo($0)) }
        camera.onVideo = { taken(.video($0)) }
        camera.onProblem = { show($0) }
    }

    private func close() {
        if let onClose { onClose() } else { side = nil }
    }

    /// It lands above the composer: back to the small card, to see it there.
    private func taken(_ source: PendingCapture.Source) {
        size = Self.small
        onTaken(source)
    }

    private func show(_ words: String) {
        problem = words
        Task {
            try? await Task.sleep(for: .seconds(4))
            if problem == words { problem = nil }
        }
    }

    private static let full = "\(MediaLimits.files) is the most in one message."

    // MARK: - What there is to add

    private var choicesSide: some View {
        ScrollView {
            AttachSheet(conversationId: conversationId, polls: onPoll != nil, onTime: {
                choosingTime = true
                size = .large
            }) { choice in
                switch choice {
                case .photos: side = .photos
                case .camera: side = .camera
                case .files: if free > 0 { choosingFiles = true } else { show(Self.full) }
                case .poll: makingPoll = true
                case .expense: addingExpense = true
                }
            }
            .padding(.top, needsClose ? 58 : 22)
        }
        .scrollBounceBehavior(.basedOnSize)
        .overlay(alignment: .topLeading) { if needsClose { RoundGlass("xmark", "Close", action: close).padding(13) } }
        .overlay(alignment: .bottom) { if let problem { Note(problem).padding(.bottom, 14) } }
        .animation(.easeOut(duration: 0.2), value: problem)
        .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let files) = result { onFiles?(files) }
        }
        // Over this card, which goes along with it once the poll is sent.
        .sheet(isPresented: $makingPoll) {
            NewPollSheet { poll in
                onPoll?(poll)
                side = nil
            }
        }
        .sheet(isPresented: $addingExpense) {
            if let conversationId { ExpenseForm(conversationId: conversationId) { side = nil } }
        }
    }

    // MARK: - The camera

    private var cameraSide: some View {
        ZStack {
            Color.black
            SnapPreview(camera: camera)
                .opacity(camera.state == .ready ? (camera.isTaking ? 0.4 : 1) : 0)
                .animation(.easeOut(duration: 0.12), value: camera.isTaking)
                .animation(.easeOut(duration: 0.25), value: camera.state)
                .gesture(SpatialTapGesture().onEnded { tap in focus(at: tap.location) })
                .simultaneousGesture(
                    MagnifyGesture()
                        .onChanged { camera.zoom(by: $0.magnification, ended: false) }
                        .onEnded { camera.zoom(by: $0.magnification, ended: true) }
                )
                .accessibilityHidden(true)
            if let focused {
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(Palette.marigold, lineWidth: 1.5)
                    .frame(width: 72, height: 72)
                    .position(focused)
                    .allowsHitTesting(false)
                    .transition(.scale(scale: 1.3).combined(with: .opacity))
            }
        }
        .ignoresSafeArea()
        .overlay { whyNoPicture }
        .overlay(alignment: .top) {
            HStack {
                if !recording { RoundGlass("xmark", "Close", action: close) }
                Spacer()
                if !recording, camera.state == .ready { more }
            }
            .overlay { if let since = camera.recordingSince { RecordingTime(since: since) } }
            .padding(13)
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 12) {
                if let problem { Note(problem) }
                ZStack {
                    if camera.state == .ready { shutter }
                    if !recording {
                        HStack {
                            RoundGlass("photo", "Photos", size: 54) { side = .photos }
                            Spacer()
                        }
                    }
                }
            }
            .modifier(AtTheFoot(low: size == Self.small, height: 78))
            .animation(.easeOut(duration: 0.2), value: problem)
        }
    }

    private func focus(at place: CGPoint) {
        guard camera.state == .ready else { return }
        camera.focus(at: place)
        withAnimation(.easeOut(duration: 0.15)) { focused = place }
        Task {
            try? await Task.sleep(for: .seconds(0.9))
            if focused == place { withAnimation { focused = nil } }
        }
    }

    @ViewBuilder
    private var whyNoPicture: some View {
        if callHasCamera {
            NoPicture("Your call is using the camera.")
        } else {
            switch camera.state {
            case .denied:
                NoPicture("To take photos and videos here, allow Qchat to use the camera.") {
                    if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
                }
            case .missing: NoPicture("There’s no camera here.")
            case .busy: NoPicture("Something else is using the camera.")
            case .starting, .ready: EmptyView()
            }
        }
    }

    /// The flash, the other camera, and videos.
    private var more: some View {
        Menu {
            if camera.hasFlash {
                Picker(selection: Bindable(camera).flash) {
                    Label("Flash off", systemImage: "bolt.slash.fill").tag(SnapCamera.Flash.off)
                    Label("Automatic flash", systemImage: "bolt.badge.automatic.fill").tag(SnapCamera.Flash.auto)
                    Label("Flash on", systemImage: "bolt.fill").tag(SnapCamera.Flash.on)
                } label: {
                    EmptyView()
                }
                .pickerStyle(.palette)
            }
            Section {
                Button("Switch camera", systemImage: "arrow.triangle.2.circlepath.camera") { camera.flip() }
                if camera.films {
                    Button("Take photo", systemImage: "camera") { Task { await camera.film(false) } }
                } else if !inCall {
                    // A call has the microphone.
                    Button("Record video", systemImage: "video") {
                        size = .large
                        Task { await camera.film(true) }
                    }
                }
            }
        } label: {
            RoundSymbol(symbol: "ellipsis")
        }
        .menuOrder(.fixed)
        .tint(Color.primary)
        .modifier(OnGlass(shape: Circle()))
        .accessibilityLabel("Camera options")
    }

    private var shutter: some View {
        Button {
            guard free > 0 else { return show(Self.full) }
            shots += 1
            if !camera.films { camera.takePhoto() } else if recording { camera.stopRecording() } else { camera.startRecording() }
        } label: {
            ZStack {
                Circle().strokeBorder(.white.opacity(0.5), lineWidth: 5).frame(width: 78, height: 78)
                RoundedRectangle(cornerRadius: recording ? 8 : 32, style: .continuous)
                    .fill(camera.films ? Color(rgb: 0xFF453A) : .white)
                    .frame(width: recording ? 32 : 62, height: recording ? 32 : 62)
            }
            .contentShape(Circle())
            .animation(.spring(duration: 0.25), value: recording)
            .animation(.easeOut(duration: 0.2), value: camera.films)
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(!camera.films ? "Take photo" : recording ? "Stop recording" : "Start recording")
    }

    // MARK: - The photos

    private var noPhotosToShow: Bool { shown == .photos && (recents.access == .none || recents.found?.isEmpty == true) }

    private var photosSide: some View {
        Group {
            if noPhotosToShow { noPhotos } else { grid }
        }
        .overlay(alignment: .top) {
            HStack {
                RoundGlass("xmark", "Close", action: close)
                Spacer()
                if recents.access == .some {
                    Button { recents.chooseMore() } label: {
                        Text("Choose more")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(Color.primary)
                            .padding(.horizontal, 16)
                            .frame(height: 44)
                            .contentShape(Capsule())
                            .modifier(OnGlass(shape: Capsule()))
                    }
                    .buttonStyle(GlassPress())
                }
            }
            .padding(13)
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 12) {
                if let problem { Note(problem) }
                ZStack {
                    HStack {
                        RoundGlass("camera", "Camera", size: 54) { side = .camera }
                        Spacer()
                        RoundGlass("magnifyingglass", "Search photos", size: 54) { searching = true }
                    }
                    if let onNext, !picked.isEmpty {
                        Button("Next · \(picked.count)", action: onNext)
                            .buttonStyle(MarigoldButtonStyle())
                            .accessibilityLabel("Next, \(picked.count) picked")
                    }
                }
            }
            .modifier(AtTheFoot(low: size == Self.small, height: 54))
            .animation(.easeOut(duration: 0.2), value: problem)
        }
        .task { await recents.open() }
        .photosPicker(
            isPresented: $searching, selection: $results, maxSelectionCount: max(1, free),
            matching: .any(of: [.images, .videos]), preferredItemEncoding: .current
        )
        .onChange(of: results) { _, items in
            guard !items.isEmpty else { return }
            results = []
            // Once the picker has gone.
            Task {
                try? await Task.sleep(for: .seconds(0.5))
                taken(.library(items))
            }
        }
    }

    private var grid: some View {
        ScrollView {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 2), count: 3), spacing: 2) {
                ForEach(recents.found ?? [], id: \.localIdentifier) { asset in
                    let order = picked.firstIndex(of: asset.localIdentifier).map { $0 + 1 }
                    PhotoTile(asset: asset, order: order) {
                        if order == nil, free == 0 { show(Self.full) } else { onPicked(asset) }
                    }
                }
            }
        }
        .contentMargins(.bottom, 100, for: .scrollContent)
        .ignoresSafeArea(edges: .bottom)
    }

    /// Why there are none, and what can be done about it.
    private var noPhotos: some View {
        VStack(spacing: 14) {
            Text(recents.access == .none
                ? "To see your photos here, allow Qchat to show them. They stay on your phone until you send one."
                : "No photos or videos yet.")
                .font(.system(size: 15))
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            if recents.access == .none {
                Button("Choose photos") { searching = true }
                    .buttonStyle(MarigoldButtonStyle())
                Button("Open Settings") {
                    if let settings = URL(string: UIApplication.openSettingsURLString) { openURL(settings) }
                }
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Palette.text)
                .buttonStyle(PressScale())
            }
        }
        .padding(.horizontal, 44)
        .padding(.bottom, 60)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// One of the grid's; `order` is its place among those picked.
private struct PhotoTile: View {
    let asset: PHAsset
    let order: Int?
    let action: () -> Void
    @State private var picture: UIImage?

    var body: some View {
        Button(action: action) {
            Palette.text.opacity(0.07)
                .overlay {
                    if let picture { Image(uiImage: picture).resizable().scaledToFill() }
                }
                .overlay(alignment: .bottomTrailing) {
                    if asset.mediaType == .video {
                        Text(durationText(seconds: asset.duration))
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1)
                            .background(.black.opacity(0.5), in: Capsule())
                            .padding(5)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: order == nil ? 0 : 12, style: .continuous))
                .scaleEffect(order == nil ? 1 : 0.88)
                .background(Palette.text.opacity(0.07))
                .overlay(alignment: .topTrailing) {
                    if let order {
                        Text("\(order)")
                            .font(.system(size: 12.5, weight: .bold))
                            .foregroundStyle(Palette.ink)
                            .frame(width: 24, height: 24)
                            .background(Palette.marigold, in: Circle())
                            .overlay { Circle().strokeBorder(.white, lineWidth: 1.5) }
                            .padding(5)
                    }
                }
                .aspectRatio(1, contentMode: .fit)
                .contentShape(Rectangle())
                .animation(.spring(duration: 0.25), value: order == nil)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(asset.mediaType == .video ? "Video" : "Photo")
        .accessibilityAddTraits(order == nil ? [] : .isSelected)
        .task(id: asset.localIdentifier) {
            for await picture in RecentMedia.pictures(of: asset, side: 400) { self.picture = picture }
        }
    }
}

/// The camera's live picture, filling its place.
private struct SnapPreview: UIViewRepresentable {
    let camera: SnapCamera

    func makeUIView(context: Context) -> Screen {
        let screen = Screen()
        screen.picture.videoGravity = .resizeAspectFill
        screen.picture.session = camera.session
        camera.show(on: screen.picture)
        return screen
    }

    func updateUIView(_ screen: Screen, context: Context) {}

    static func dismantleUIView(_ screen: Screen, coordinator: ()) {
        screen.picture.session = nil
    }

    final class Screen: UIView {
        override static var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var picture: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    }
}

/// The card's own buttons at its foot, level with each other on both sides:
/// the middle of them is 64 points up in the small card, and clear of the
/// home bar in the large one.
private struct AtTheFoot: ViewModifier {
    let low: Bool
    let height: CGFloat

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 23)
            .padding(.bottom, (low ? 64 : 84) - height / 2)
            .frame(maxHeight: .infinity, alignment: .bottom)
            .ignoresSafeArea(.container, edges: .bottom)
    }
}

/// A round glass button.
private struct RoundGlass: View {
    let symbol: String
    let label: String
    let size: CGFloat
    let action: () -> Void

    init(_ symbol: String, _ label: String, size: CGFloat = 44, action: @escaping () -> Void) {
        self.symbol = symbol
        self.label = label
        self.size = size
        self.action = action
    }

    var body: some View {
        Button(action: action) { RoundSymbol(symbol: symbol, size: size).modifier(OnGlass(shape: Circle())) }
            .buttonStyle(GlassPress())
            .accessibilityLabel(label)
    }
}

private struct RoundSymbol: View {
    let symbol: String
    var size: CGFloat = 44

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.4, weight: .medium))
            .foregroundStyle(Color.primary)
            .frame(width: size, height: size)
            .contentShape(Circle())
    }
}

/// Apple's glass, which shows what's under it and answers the finger; see-
/// through material on systems without it.
private struct OnGlass<Outline: Shape>: ViewModifier {
    let shape: Outline

    func body(content: Content) -> some View {
        if #available(iOS 26, *) {
            content.glassEffect(.regular.interactive(), in: shape)
        } else {
            content.background(.ultraThinMaterial, in: shape)
        }
    }
}

/// Glass moves by itself when it's pressed.
private struct GlassPress: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        if #available(iOS 26, *) { configuration.label } else { PressScale().makeBody(configuration: configuration) }
    }
}

/// Why there's no picture, and a way to change it when there is one.
private struct NoPicture: View {
    let words: String
    let openSettings: (() -> Void)?

    init(_ words: String, openSettings: (() -> Void)? = nil) {
        self.words = words
        self.openSettings = openSettings
    }

    var body: some View {
        VStack(spacing: 14) {
            Text(words)
                .font(.system(size: 15))
                .foregroundStyle(.white.opacity(0.85))
                .multilineTextAlignment(.center)
            if let openSettings {
                Button(action: openSettings) {
                    Text("Open Settings")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 20)
                        .frame(height: 44)
                        .background(Palette.marigold, in: Capsule())
                }
                .buttonStyle(PressScale())
            }
        }
        .padding(.horizontal, 44)
    }
}

/// A few words over the picture that go by themselves.
private struct Note: View {
    let words: String
    init(_ words: String) { self.words = words }

    var body: some View {
        Text(words)
            .font(.system(size: 13.5, weight: .medium))
            .foregroundStyle(.white)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .transition(.opacity)
    }
}

/// How long a video has been recording, and how long it can be.
private struct RecordingTime: View {
    let since: Date

    var body: some View {
        TimelineView(.periodic(from: since, by: 1)) { now in
            let seconds = min(max(0, now.date.timeIntervalSince(since)), SnapCamera.longestVideo)
            Text("\(durationText(seconds: seconds)) of \(durationText(seconds: SnapCamera.longestVideo))")
                .font(.system(size: 14, weight: .semibold).monospacedDigit())
                .foregroundStyle(.white)
                .padding(.horizontal, 12)
                .frame(height: 30)
                .background(Color(rgb: 0xD93025), in: Capsule())
                .accessibilityLabel("Recording, \(durationText(seconds: seconds))")
        }
    }
}

/// Sets the composer on the card with the camera or the photos while that's
/// open, the way it sits on the keyboard.
struct OnMediaSheet: ViewModifier {
    let tray: AttachmentTray?
    let conversationId: String?
    let onPoll: ((NewPoll) -> Void)?
    /// Back to the text, with the keyboard.
    let type: () -> Void
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height
    /// Where the card starts, in the window.
    @State private var top: CGFloat?
    /// Where it starts when it's as tall as the keyboard, for when it isn't
    /// there yet: as it was last.
    private static var usual: CGFloat?

    /// Elsewhere (an iPad, a phone on its side) it's over the chat instead.
    private var sitsUnder: Bool { width == .compact && height == .regular }

    private var lift: CGFloat {
        // The card with the time takes its own room (OnTimeCard).
        guard sitsUnder, let tray, tray.holdsBottom, !tray.showsTime else { return 0 }
        let window = TypingField.window
        let floor = (window?.bounds.height ?? 0) - (window?.safeAreaInsets.bottom ?? 0)
        let card = (tray.panel == nil ? nil : top) ?? Self.usual ?? floor * 0.62
        // Dragged up it goes over the composer, which stays where it is.
        return min(max(0, floor - card), floor / 2)
    }

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            content
            Color.clear.frame(height: lift)
        }
        .animation(.smooth(duration: 0.3), value: lift)
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            // Once the room for it is known.
            Task { tray?.keyboardCame() }
        }
        .task(id: top) {
            // Where it comes to rest, not where it's dragged through.
            guard let top, sitsUnder, (try? await Task.sleep(for: .milliseconds(400))) != nil else { return }
            if tray?.panel != nil, let window = TypingField.window, top > window.bounds.height / 2 { Self.usual = top }
        }
        .sheet(isPresented: Binding(get: { tray?.panel != nil }, set: { if !$0 { tray?.panel = nil } }), onDismiss: { top = nil }) {
            if let tray {
                @Bindable var tray = tray
                MediaSheet(
                    side: $tray.panel, conversationId: conversationId, free: tray.room, picked: tray.picked,
                    onPicked: { tray.toggle($0) }, onTaken: { tray.add($0) }, onFiles: { tray.add(files: $0) },
                    onPoll: onPoll, onClose: type, onMoved: { top = $0 }, isUnderComposer: sitsUnder
                )
                .presentationBackgroundInteraction(.enabled(upThrough: MediaSheet.small))
            }
        }
    }
}

extension View {
    /// Above the card with the camera and the photos, which is where the
    /// keyboard would be: no room is made for the keyboard as well.
    func aboveMediaSheet(_ tray: AttachmentTray) -> some View {
        ignoresSafeArea(tray.holdsBottom ? .keyboard : [], edges: .bottom)
            .background { KeyboardRoom(tray: tray) }
    }
}

/// Measures what the keyboard takes of a page.
private struct KeyboardRoom: View {
    let tray: AttachmentTray

    private final class Edges { var (above, floor) = (CGFloat.zero, CGFloat.zero) }
    @State private var edges = Edges()

    var body: some View {
        ZStack {
            edge { edges.above = $0 }
            edge { edges.floor = $0 }.ignoresSafeArea(.keyboard, edges: .bottom)
        }
        .accessibilityHidden(true)
    }

    private func edge(_ found: @escaping (CGFloat) -> Void) -> some View {
        Color.clear.onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: {
            found($0)
            tray.keyboard = max(0, edges.floor - edges.above)
        }
    }
}
#endif
