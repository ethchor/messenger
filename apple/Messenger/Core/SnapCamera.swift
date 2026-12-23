#if os(iOS)
import AVFoundation
import os
import UIKit

/// The camera for photos and videos to send, live in a card under the
/// composer or over the chats.
///
/// A photo is cut to what the card showed, so nothing goes along that wasn't
/// in sight.
@MainActor
@Observable
final class SnapCamera {
    enum State {
        case starting, ready
        /// Not allowed; it's turned on in Settings.
        case denied
        /// There's none, as in the simulator.
        case missing
        /// Something else has it: a call, or another app beside this one.
        case busy
    }

    enum Flash: String { case off, auto, on }

    /// Long enough for most, and short enough to still be sent.
    static let longestVideo: TimeInterval = 120

    private(set) var state = State.starting
    private(set) var isFront = false
    private(set) var hasFlash = false
    /// For videos rather than photos.
    private(set) var films = false
    /// Since when it's been recording.
    private(set) var recordingSince: Date?
    /// A photo is being taken.
    private(set) var isTaking = false

    var flash = Flash(rawValue: UserDefaults.standard.string(forKey: "camera.flash") ?? "") ?? .auto {
        didSet { UserDefaults.standard.set(flash.rawValue, forKey: "camera.flash") }
    }

    /// A photo as it came from the camera.
    @ObservationIgnored var onPhoto: ((Data) -> Void)?
    /// A video, in a file that's whoever gets it's to delete.
    @ObservationIgnored var onVideo: ((URL) -> Void)?
    /// It didn't work, in words for the person taking it.
    @ObservationIgnored var onProblem: ((String) -> Void)?

    @ObservationIgnored private let core = SnapSession()
    @ObservationIgnored private weak var layer: AVCaptureVideoPreviewLayer?
    @ObservationIgnored private var turning: AVCaptureDevice.RotationCoordinator?
    @ObservationIgnored private var turned: NSKeyValueObservation?
    @ObservationIgnored private var listening: [NSObjectProtocol] = []
    @ObservationIgnored private var isOpen = false
    /// What it's running on.
    @ObservationIgnored private var device: AVCaptureDevice?
    /// When it last started again after an error.
    @ObservationIgnored private var startedAgain: Date?
    /// Thrown away rather than sent once it ends.
    @ObservationIgnored private var dropsVideo = false

    static var exists: Bool { SnapSession.camera(front: false) != nil || SnapSession.camera(front: true) != nil }

    // MARK: - On and off

    func open() async {
        guard !isOpen else { return }
        guard Self.exists else { return state = .missing }
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: break
        case .notDetermined:
            guard await AVCaptureDevice.requestAccess(for: .video) else { return state = .denied }
        default: return state = .denied
        }
        // Closed again while it asked.
        guard !Task.isCancelled, !isOpen else { return }
        isOpen = true
        listen()
        await use(front: isFront)
    }

    func close() {
        guard isOpen else { return }
        isOpen = false
        if recordingSince != nil {
            dropsVideo = true
            core.stopRecording()
            recordingSince = nil
        }
        listening.forEach(NotificationCenter.default.removeObserver)
        listening = []
        turned = nil
        turning = nil
        device = nil
        films = false
        state = .starting
        core.stop()
    }

    func flip() {
        guard state == .ready, recordingSince == nil else { return }
        Task { await use(front: !isFront) }
    }

    private func use(front: Bool) async {
        switch await core.start(front: front, films: films) {
        case .overtaken: break
        case .failed: state = .busy
        case .running(let camera, let flash):
            device = camera
            isFront = camera.position == .front
            hasFlash = flash
            follow(camera)
            state = .ready
        }
    }

    /// After an error. If that comes right back, it's left at that.
    private func startAgain() {
        if let startedAgain, startedAgain.timeIntervalSinceNow > -3 { return state = .busy }
        startedAgain = .now
        Task { await use(front: isFront) }
    }

    private func listen() {
        // Not with the main queue here: whoever posts would wait for it, and
        // that's the camera's own queue.
        func on(_ name: Notification.Name, of object: AnyObject? = nil, _ act: @escaping @MainActor @Sendable (SnapCamera) -> Void) -> NSObjectProtocol {
            NotificationCenter.default.addObserver(forName: name, object: object, queue: nil) { [weak self] _ in
                Task { @MainActor in
                    if let self, self.isOpen { act(self) }
                }
            }
        }
        listening = [
            on(AVCaptureSession.wasInterruptedNotification, of: core.session) { $0.state = .busy },
            on(AVCaptureSession.interruptionEndedNotification, of: core.session) { if $0.device != nil { $0.state = .ready } },
            on(AVCaptureSession.runtimeErrorNotification, of: core.session) { $0.startAgain() },
            on(AVCaptureDevice.subjectAreaDidChangeNotification) { $0.core.focus(at: nil) },
        ]
    }

    // MARK: - What it shows

    var session: AVCaptureSession { core.session }

    /// The layer that shows it, so photos can be cut to what's seen there.
    func show(on layer: AVCaptureVideoPreviewLayer) {
        self.layer = layer
        if let device { follow(device) }
    }

    /// Keeps the picture upright however the phone is held.
    private func follow(_ camera: AVCaptureDevice) {
        guard let layer else { return }
        let coordinator = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: layer)
        turning = coordinator
        turned = coordinator.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial, .new]) { [weak layer] coordinator, _ in
            let angle = coordinator.videoRotationAngleForHorizonLevelPreview
            DispatchQueue.main.async {
                guard let connection = layer?.connection, connection.isVideoRotationAngleSupported(angle) else { return }
                connection.videoRotationAngle = angle
            }
        }
    }

    /// Zooms from where it was when the fingers came down.
    func zoom(by scale: CGFloat, ended: Bool) { core.zoom(by: scale, ended: ended) }

    /// Focuses on a place in the picture, given in the layer's points.
    func focus(at point: CGPoint) {
        guard state == .ready, let layer else { return }
        core.focus(at: layer.captureDevicePointConverted(fromLayerPoint: point))
    }

    // MARK: - Photos

    func takePhoto() {
        guard state == .ready, !isTaking, recordingSince == nil else { return }
        isTaking = true
        let seen = layer.map { $0.metadataOutputRectConverted(fromLayerRect: $0.bounds) } ?? CGRect(x: 0, y: 0, width: 1, height: 1)
        let angle = turning?.videoRotationAngleForHorizonLevelCapture
        let light: AVCaptureDevice.FlashMode = switch flash { case .off: .off; case .auto: .auto; case .on: .on }
        Task {
            let photo = await core.takePhoto(flash: light, angle: angle, seen: seen)
            isTaking = false
            if let photo { onPhoto?(photo) } else { onProblem?("The photo couldn’t be taken. Try again.") }
        }
    }

    // MARK: - Videos

    /// Between photos and videos. A video has sound when the microphone is allowed.
    func film(_ on: Bool) async {
        guard state == .ready, recordingSince == nil, films != on else { return }
        films = on
        var sound = false
        if on {
            switch VoiceRecorder.access {
            case .allowed: sound = true
            case .notAsked: sound = await VoiceRecorder.requestAccess()
            case .denied: break
            }
            if !sound { onProblem?("Videos have no sound until you allow the microphone in Settings.") }
        }
        guard isOpen, films == on else { return }
        await core.film(on, sound: sound)
    }

    func startRecording() {
        guard state == .ready, films, recordingSince == nil else { return }
        dropsVideo = false
        recordingSince = .now
        let file = AppFiles.outgoingFile(extension: "mov")
        core.record(to: file, angle: turning?.videoRotationAngleForHorizonLevelCapture, light: flash == .on, longest: Self.longestVideo) { [weak self] worked in
            Task { @MainActor in
                guard let self else { return AppFiles.delete(file) }
                self.recordingSince = nil
                if worked, !self.dropsVideo {
                    self.onVideo?(file)
                } else {
                    AppFiles.delete(file)
                    if !self.dropsVideo { self.onProblem?("The video couldn’t be recorded. Try again.") }
                }
            }
        }
    }

    func stopRecording() {
        guard recordingSince != nil else { return }
        core.stopRecording()
    }
}

extension AppFiles {
    static func delete(_ file: URL) { try? FileManager.default.removeItem(at: file) }
}

/// The session and its parts, all touched on one queue, away from the screen.
///
/// The screen never waits for that queue, and the queue never for the screen:
/// with both, the app stands still.
private final class SnapSession: NSObject, @unchecked Sendable {
    enum Start {
        case running(AVCaptureDevice, hasFlash: Bool)
        /// It can't be had.
        case failed
        /// It was stopped, or started anew, before it was ready.
        case overtaken
    }

    let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "messenger.camera")
    private let photos = AVCapturePhotoOutput()
    private let movies = AVCaptureMovieFileOutput()
    private var camera: AVCaptureDeviceInput?
    private var sound: AVCaptureDeviceInput?
    /// Kept until their photo is done.
    private var takers: [Int64: PhotoTaker] = [:]
    private var recorded: ((Bool) -> Void)?
    private var zoomedFrom: CGFloat?
    /// Starts and stops, counted. When some are waiting for the queue, only
    /// the last is worth doing.
    private let asked = OSAllocatedUnfairLock(initialState: 0)

    /// The back's lenses as one, so it zooms through them and focuses close
    /// up; else the plain one.
    static func camera(front: Bool) -> AVCaptureDevice? {
        let kinds: [AVCaptureDevice.DeviceType] = front
            ? [.builtInTrueDepthCamera, .builtInWideAngleCamera]
            : [.builtInTripleCamera, .builtInDualWideCamera, .builtInDualCamera, .builtInWideAngleCamera]
        let found = AVCaptureDevice.DiscoverySession(deviceTypes: kinds, mediaType: .video, position: front ? .front : .back).devices
        return kinds.lazy.compactMap { kind in found.first { $0.deviceType == kind } }.first
    }

    /// The zoom at which it looks like the usual lens: with a wider one, 1 is that.
    private static func usualZoom(_ camera: AVCaptureDevice) -> CGFloat {
        guard camera.constituentDevices.first?.deviceType == .builtInUltraWideCamera,
              let first = camera.virtualDeviceSwitchOverVideoZoomFactors.first else { return 1 }
        return CGFloat(truncating: first)
    }

    private func ask() -> Int { asked.withLock { $0 += 1; return $0 } }
    private func isLast(_ turn: Int) -> Bool { asked.withLock { $0 == turn } }

    /// Runs on the front or back camera. Asked for on the main actor, as
    /// stopping is, so they're done in the order they were asked for.
    @MainActor
    func start(front: Bool, films: Bool) async -> Start {
        let turn = ask()
        let start: Start = await withCheckedContinuation { done in
            queue.async {
                guard self.isLast(turn) else { return done.resume(returning: .overtaken) }
                let camera = self.begin(front: front, films: films)
                done.resume(returning: camera.map { .running($0, hasFlash: self.photos.supportedFlashModes.contains(.on)) } ?? .failed)
            }
        }
        return isLast(turn) ? start : .overtaken
    }

    private func begin(front: Bool, films: Bool) -> AVCaptureDevice? {
        guard let device = Self.camera(front: front) ?? Self.camera(front: !front) else { return nil }
        // Closed and opened again at once: it's still on.
        if session.isRunning, camera?.device == device, films == session.outputs.contains(movies) { return device }
        guard let input = try? AVCaptureDeviceInput(device: device) else { return nil }
        session.beginConfiguration()
        if !films { leaveMovies() }
        let before = camera
        if let before { session.removeInput(before) }
        guard session.canAddInput(input) else {
            if let before { session.addInput(before) }
            session.commitConfiguration()
            return nil
        }
        session.addInput(input)
        camera = input
        if !session.outputs.contains(photos), session.canAddOutput(photos) {
            session.sessionPreset = .photo
            session.addOutput(photos)
        }
        session.commitConfiguration()
        adjust(device) { $0.videoZoomFactor = Self.usualZoom(device) }
        if !session.isRunning { session.startRunning() }
        return session.isRunning ? device : nil
    }

    @MainActor
    func stop() {
        let turn = ask()
        queue.async {
            guard self.isLast(turn) else { return }
            if self.session.isRunning { self.session.stopRunning() }
            self.session.beginConfiguration()
            self.session.inputs.forEach(self.session.removeInput)
            self.session.outputs.forEach(self.session.removeOutput)
            self.session.commitConfiguration()
            self.camera = nil
            self.sound = nil
        }
    }

    private func adjust(_ device: AVCaptureDevice, _ change: (AVCaptureDevice) -> Void) {
        guard (try? device.lockForConfiguration()) != nil else { return }
        change(device)
        device.unlockForConfiguration()
    }

    func zoom(by scale: CGFloat, ended: Bool) {
        queue.async {
            guard let device = self.camera?.device else { return }
            let from = self.zoomedFrom ?? device.videoZoomFactor
            self.zoomedFrom = ended ? nil : from
            let most = min(device.maxAvailableVideoZoomFactor, Self.usualZoom(device) * 10)
            self.adjust(device) { $0.videoZoomFactor = min(max(from * scale, $0.minAvailableVideoZoomFactor), most) }
        }
    }

    /// Focuses and measures the light there; nil goes back to the middle.
    func focus(at point: CGPoint?) {
        queue.async {
            guard let device = self.camera?.device else { return }
            self.adjust(device) {
                let place = point ?? CGPoint(x: 0.5, y: 0.5)
                if $0.isFocusPointOfInterestSupported, $0.isFocusModeSupported(.continuousAutoFocus) {
                    $0.focusPointOfInterest = place
                    $0.focusMode = .continuousAutoFocus
                }
                if $0.isExposurePointOfInterestSupported, $0.isExposureModeSupported(.continuousAutoExposure) {
                    $0.exposurePointOfInterest = place
                    $0.exposureMode = .continuousAutoExposure
                }
                // Until what's in front of it changes.
                $0.isSubjectAreaChangeMonitoringEnabled = point != nil
            }
        }
    }

    // MARK: Photos

    /// Takes a photo and cuts it to `seen`: the part of the whole picture
    /// that was on the screen.
    func takePhoto(flash: AVCaptureDevice.FlashMode, angle: CGFloat?, seen: CGRect) async -> Data? {
        await withCheckedContinuation { done in
            queue.async {
                guard self.session.isRunning, let connection = self.photos.connection(with: .video), connection.isActive else {
                    return done.resume(returning: nil)
                }
                if let angle, connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
                let settings = AVCapturePhotoSettings()
                if self.photos.supportedFlashModes.contains(flash) { settings.flashMode = flash }
                let id = settings.uniqueID
                let taker = PhotoTaker(seen: seen) { photo in
                    self.queue.async { self.takers[id] = nil }
                    done.resume(returning: photo)
                }
                self.takers[id] = taker
                self.photos.capturePhoto(with: settings, delegate: taker)
            }
        }
    }

    // MARK: Videos

    func film(_ on: Bool, sound wanted: Bool) async {
        await withCheckedContinuation { done in
            queue.async {
                self.session.beginConfiguration()
                if on {
                    if self.session.canSetSessionPreset(.hd1920x1080) { self.session.sessionPreset = .hd1920x1080 }
                    if !self.session.outputs.contains(self.movies), self.session.canAddOutput(self.movies) { self.session.addOutput(self.movies) }
                    if wanted, self.sound == nil, let microphone = AVCaptureDevice.default(for: .audio),
                       let input = try? AVCaptureDeviceInput(device: microphone), self.session.canAddInput(input) {
                        self.session.addInput(input)
                        self.sound = input
                    }
                } else {
                    self.leaveMovies()
                }
                self.session.commitConfiguration()
                // A change of quality goes back to the widest lens.
                if let device = self.camera?.device { self.adjust(device) { $0.videoZoomFactor = Self.usualZoom(device) } }
                done.resume()
            }
        }
    }

    /// Back to photos, while it's being set up.
    private func leaveMovies() {
        guard session.outputs.contains(movies) else { return }
        session.removeOutput(movies)
        if let sound { session.removeInput(sound) }
        sound = nil
        session.sessionPreset = .photo
    }

    func record(to file: URL, angle: CGFloat?, light: Bool, longest: TimeInterval, done: @escaping (Bool) -> Void) {
        queue.async {
            guard let connection = self.movies.connection(with: .video), connection.isActive, !self.movies.isRecording else { return done(false) }
            if let angle, connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
            if connection.isVideoStabilizationSupported { connection.preferredVideoStabilizationMode = .auto }
            if light { self.shine(true) }
            self.movies.maxRecordedDuration = CMTime(seconds: longest, preferredTimescale: 600)
            self.recorded = done
            self.movies.startRecording(to: file, recordingDelegate: self)
        }
    }

    func stopRecording() {
        queue.async { if self.movies.isRecording { self.movies.stopRecording() } }
    }

    private func shine(_ on: Bool) {
        guard let device = camera?.device, device.hasTorch, device.isTorchModeSupported(on ? .on : .off) else { return }
        adjust(device) { $0.torchMode = on ? .on : .off }
    }
}

extension SnapSession: AVCaptureFileOutputRecordingDelegate {
    func fileOutput(_ output: AVCaptureFileOutput, didFinishRecordingTo file: URL, from connections: [AVCaptureConnection], error: Error?) {
        // Stopped at the longest, or by a call: what's there is still good.
        let whole = error == nil || (error as NSError?)?.userInfo[AVErrorRecordingSuccessfullyFinishedKey] as? Bool == true
        queue.async {
            self.shine(false)
            self.recorded?(whole)
            self.recorded = nil
        }
    }
}

/// Waits for one photo.
private final class PhotoTaker: NSObject, AVCapturePhotoCaptureDelegate {
    private let seen: CGRect
    private var done: ((Data?) -> Void)?

    init(seen: CGRect, done: @escaping (Data?) -> Void) {
        self.seen = seen
        self.done = done
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishProcessingPhoto photo: AVCapturePhoto, error: Error?) {
        guard error == nil else { return finish(nil) }
        finish(Self.cut(photo, to: seen))
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishCaptureFor settings: AVCaptureResolvedPhotoSettings, error: Error?) {
        // Usually there already; this is for one that never came.
        finish(nil)
    }

    private func finish(_ photo: Data?) {
        done?(photo)
        done = nil
    }

    /// The part that was seen, in the camera's own coordinates, then upright.
    private static func cut(_ photo: AVCapturePhoto, to seen: CGRect) -> Data? {
        guard let whole = photo.cgImageRepresentation() else { return photo.fileDataRepresentation() }
        let size = CGSize(width: whole.width, height: whole.height)
        let part = CGRect(x: seen.minX * size.width, y: seen.minY * size.height, width: seen.width * size.width, height: seen.height * size.height)
            .integral.intersection(CGRect(origin: .zero, size: size))
        let picture = part.isEmpty ? whole : whole.cropping(to: part) ?? whole
        let turn = (photo.metadata[String(kCGImagePropertyOrientation)] as? UInt32).flatMap(CGImagePropertyOrientation.init) ?? .up
        return UIImage(cgImage: picture, scale: 1, orientation: UIImage.Orientation(turn)).jpegData(compressionQuality: 0.95)
    }
}

private extension UIImage.Orientation {
    init(_ turn: CGImagePropertyOrientation) {
        self = switch turn {
        case .up: .up
        case .upMirrored: .upMirrored
        case .down: .down
        case .downMirrored: .downMirrored
        case .left: .left
        case .leftMirrored: .leftMirrored
        case .right: .right
        case .rightMirrored: .rightMirrored
        }
    }
}
#endif
