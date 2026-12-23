#if os(iOS)
import AVFoundation
import Photos
import PhotosUI
import SwiftUI

/// The camera, or the newest photos and videos, in a card at the bottom of
/// the screen: where the keyboard would be, with the composer right above it.
/// Dragged up, it grows to the whole screen. Android's MediaSheet.kt is the
/// same.
struct MediaSheet: View {
    /// What it shows; nil closes it.
    @Binding var side: MediaSide?
    /// How many more files fit.
    let free: Int
    /// Which of the phone's photos are picked, in order.
    let picked: [String]
    /// Tapped: in if it wasn't, out if it was.
    let onPicked: (PHAsset) -> Void
    let onTaken: (PendingCapture.Source) -> Void
    /// Goes on with what's picked. Nil where it's in the message at once.
    var onNext: (() -> Void)?
    /// Where the card starts, in the window.
    var onMoved: ((CGFloat) -> Void)?

    @Environment(AppModel.self) private var model
    @Environment(AppLock.self) private var lock
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    @State private var camera = SnapCamera()
    @State private var recents = RecentMedia()
    @State private var size = Self.small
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

    var body: some View {
        Group {
            if side == .photos { photosSide } else { cameraSide }
        }
        .overlay(alignment: .top) {
            Capsule()
                .fill(side == .photos ? Palette.secondary.opacity(0.45) : .white.opacity(0.95))
                .frame(width: 38, height: 5)
                .padding(.top, 8)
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
        .presentationBackground(side == .photos ? Palette.surface : .black)
        .presentationContentInteraction(.resizes)
        .interactiveDismissDisabled(recording)
        .sensoryFeedback(.impact(weight: .medium), trigger: shots)
        .task(id: wantsCamera) {
            if wantsCamera { await camera.open() } else { camera.close() }
        }
        .onAppear(perform: listen)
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
                if !recording { RoundGlass("xmark", "Close") { side = nil } }
                Spacer()
                if !recording, camera.state == .ready { more }
            }
            .overlay { if let since = camera.recordingSince { RecordingTime(since: since) } }
            .padding(14)
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 12) {
                if let problem { Note(problem) }
                ZStack {
                    if camera.state == .ready { shutter }
                    if !recording {
                        HStack {
                            RoundGlass("photo.on.rectangle", "Photos", size: 46) { side = .photos }
                            Spacer()
                        }
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 14)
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
                NoPicture("To take photos and videos here, allow Messenger to use the camera.") {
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
                Picker("Flash", selection: Bindable(camera).flash) {
                    Label("Flash off", systemImage: "bolt.slash.fill").tag(SnapCamera.Flash.off)
                    Label("Automatic flash", systemImage: "bolt.badge.automatic.fill").tag(SnapCamera.Flash.auto)
                    Label("Flash on", systemImage: "bolt.fill").tag(SnapCamera.Flash.on)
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
            RoundGlassFace(symbol: "ellipsis", size: 40)
        }
        .accessibilityLabel("Camera options")
    }

    private var shutter: some View {
        Button {
            guard free > 0 else { return show("\(MediaLimits.files) is the most in one message.") }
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

    private var photosSide: some View {
        VStack(spacing: 0) {
            HStack {
                RoundGlass("xmark", "Close", light: true) { side = nil }
                Spacer()
                if recents.access == .some {
                    Button("Choose more") { recents.chooseMore() }
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Palette.text)
                        .padding(.horizontal, 12)
                        .frame(height: 40)
                        .buttonStyle(PressScale())
                }
            }
            .padding(.horizontal, 14)
            .padding(.top, 12)
            .padding(.bottom, 8)
            .contentShape(Rectangle())
            if recents.access == .none || recents.found?.isEmpty == true { noPhotos } else { grid }
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 12) {
                if let problem { Note(problem) }
                ZStack {
                    HStack {
                        RoundGlass("camera", "Camera", size: 46) { side = .camera }
                        Spacer()
                        RoundGlass("magnifyingglass", "Search photos", size: 46) { searching = true }
                    }
                    if let onNext, !picked.isEmpty {
                        Button("Next · \(picked.count)", action: onNext)
                            .buttonStyle(MarigoldButtonStyle())
                            .accessibilityLabel("Next, \(picked.count) picked")
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 14)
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
                        if order == nil, free == 0 { show("\(MediaLimits.files) is the most in one message.") } else { onPicked(asset) }
                    }
                }
            }
        }
        .contentMargins(.bottom, 74, for: .scrollContent)
        .ignoresSafeArea(edges: .bottom)
    }

    /// Why there are none, and what can be done about it.
    private var noPhotos: some View {
        VStack(spacing: 14) {
            Text(recents.access == .none
                ? "To see your photos here, allow Messenger to show them. They stay on your phone until you send one."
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

/// A round see-through button, over the camera or the photos.
private struct RoundGlass: View {
    let symbol: String
    let label: String
    let size: CGFloat
    let light: Bool
    let action: () -> Void

    init(_ symbol: String, _ label: String, size: CGFloat = 40, light: Bool = false, action: @escaping () -> Void) {
        self.symbol = symbol
        self.label = label
        self.size = size
        self.light = light
        self.action = action
    }

    var body: some View {
        Button(action: action) { RoundGlassFace(symbol: symbol, size: size, light: light) }
            .buttonStyle(PressScale())
            .accessibilityLabel(label)
    }
}

private struct RoundGlassFace: View {
    let symbol: String
    let size: CGFloat
    /// On a plain page rather than on a picture.
    var light = false

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.4, weight: .semibold))
            .foregroundStyle(light ? Palette.text : .white)
            .frame(width: size, height: size)
            .background {
                if light {
                    Circle().fill(Palette.text.opacity(0.08))
                } else {
                    Circle().fill(.ultraThinMaterial).environment(\.colorScheme, .dark)
                }
            }
            .contentShape(Circle())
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
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height
    /// Where the card starts, and where the composer's room ends, in the window.
    @State private var top: CGFloat?
    @State private var bottom: CGFloat = 0

    /// Elsewhere (an iPad, a phone on its side) it's over the chat instead.
    private var sitsUnder: Bool { width == .compact && height == .regular }

    private var lift: CGFloat {
        guard sitsUnder, tray?.panel != nil, let top else { return 0 }
        // Dragged up it goes over the composer, which stays where it is.
        return min(max(0, bottom - top), bottom / 2)
    }

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            content
            Color.clear.frame(height: lift)
        }
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { bottom = $0 }
        .animation(.smooth(duration: 0.3), value: lift)
        .sheet(isPresented: Binding(get: { tray?.panel != nil }, set: { if !$0 { tray?.panel = nil } }), onDismiss: { top = nil }) {
            if let tray {
                @Bindable var tray = tray
                MediaSheet(
                    side: $tray.panel, free: tray.room, picked: tray.picked,
                    onPicked: { tray.toggle($0) }, onTaken: { tray.add($0) }, onMoved: { top = $0 }
                )
                .presentationBackgroundInteraction(.enabled(upThrough: MediaSheet.small))
            }
        }
    }
}
#endif
