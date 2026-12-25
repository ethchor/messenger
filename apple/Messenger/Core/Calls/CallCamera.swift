import AVFoundation
import LiveKit

/// Our camera in a call.
///
/// LiveKit shows and sends one and the same track, and attaches its
/// encryption a moment after publishing it. So there are two here: one from
/// the camera, for us to see ourselves, which is never sent; and one that is,
/// which gets the camera's pictures only while they're sure to be encrypted,
/// and black otherwise.
@MainActor
final class CallCamera {
    /// To see ourselves.
    let preview: LocalVideoTrack
    /// What the others get.
    let outgoing: LocalVideoTrack
    /// It faces us rather than away.
    private(set) var isFront = true
    /// The system has it for now: the phone is locked, or the call's window
    /// is tucked away at the edge.
    private(set) var isTaken = false
    /// Told when that changes.
    var onTaken: ((Bool) -> Void)?

    private let relay: CameraRelay
    private var watching: [NSObjectProtocol] = []
    #if DEBUG
    private var testPicture: TestPicture?
    #endif

    /// Opens the camera. Throws when there's none, or it isn't allowed.
    init() async throws {
        #if DEBUG
        preview = await TestPicture.isWanted ? .createBufferTrack(name: "preview", source: .camera, options: Self.sent) : Self.cameraTrack()
        #else
        preview = await Self.cameraTrack()
        #endif
        outgoing = await .createBufferTrack(name: Track.cameraName, source: .camera, options: Self.sent)
        guard let sender = outgoing.capturer as? BufferCapturer else { throw LiveKitError(.invalidState) }
        relay = CameraRelay(to: sender)
        preview.add(videoRenderer: relay)
        #if DEBUG
        if TestPicture.isWanted { testPicture = TestPicture(for: preview) }
        #endif
        #if os(iOS)
        if let camera = preview.capturer as? CameraCapturer { goOnOffScreen(camera) }
        #endif
        try await preview.start()
    }

    #if os(iOS)
    /// Off screen it goes on while the call floats over other apps (from iOS
    /// 18; this has to be said before it starts). Whenever the system takes it
    /// all the same, there are no new pictures, and the others mustn't be left
    /// with the last one.
    private func goOnOffScreen(_ camera: CameraCapturer) {
        if camera.isMultitaskingAccessSupported { camera.isMultitaskingAccessEnabled = true }
        for (name, taken) in [(AVCaptureSession.wasInterruptedNotification, true), (AVCaptureSession.interruptionEndedNotification, false)] {
            watching.append(NotificationCenter.default.addObserver(forName: name, object: camera.captureSession, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.set(taken: taken) }
            })
        }
    }

    private func set(taken: Bool) {
        guard taken != isTaken else { return }
        isTaken = taken
        onTaken?(taken)
    }
    #endif

    private static let sent = BufferCaptureOptions(dimensions: .h720_169, fps: 30)

    private static func cameraTrack() async -> LocalVideoTrack {
        await .createCameraTrack(name: "preview", options: CameraCaptureOptions(position: .front, dimensions: .h720_169, fps: 30))
    }

    /// Whether we may use the camera; asks, the first time.
    static func isAllowed() async -> Bool {
        #if DEBUG
        if TestPicture.isWanted { return true }
        #endif
        return switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: true
        case .notDetermined: await AVCaptureDevice.requestAccess(for: .video)
        default: false
        }
    }

    /// The same, without asking.
    static var isAllowedAlready: Bool {
        #if DEBUG
        if TestPicture.isWanted { return true }
        #endif
        return AVCaptureDevice.authorizationStatus(for: .video) == .authorized
    }

    /// Lets the camera's pictures through to the others, or black in their place.
    func set(open: Bool) { relay.set(open: open) }

    /// Whether there's another side to turn to.
    static func canFlip() async -> Bool {
        #if DEBUG
        if TestPicture.isWanted { return true }
        #endif
        return await (try? CameraCapturer.canSwitchPosition()) ?? false
    }

    func flip() async {
        guard let camera = preview.capturer as? CameraCapturer else { return isFront.toggle() }
        _ = try? await camera.switchCameraPosition()
        isFront = camera.position != .back
    }

    func close() async {
        relay.set(open: false)
        watching.forEach(NotificationCenter.default.removeObserver)
        watching = []
        preview.remove(videoRenderer: relay)
        #if DEBUG
        testPicture?.stop()
        #endif
        try? await preview.stop()
        try? await outgoing.stop()
    }
}

/// Hands each of the camera's pictures on to the track that's sent, or black.
private final class CameraRelay: NSObject, VideoRenderer, @unchecked Sendable {
    private let sender: BufferCapturer
    private let lock = NSLock()
    private var open = false
    private var black: CVPixelBuffer?

    init(to sender: BufferCapturer) { self.sender = sender }

    @MainActor var isAdaptiveStreamEnabled: Bool { true }
    @MainActor var adaptiveStreamSize: CGSize { .zero }

    func set(open: Bool) { lock.withLock { self.open = open } }

    func render(frame: VideoFrame, captureDevice _: AVCaptureDevice?, captureOptions _: VideoCaptureOptions?) {
        let isOpen = lock.withLock { open }
        let (width, height) = (Int(frame.dimensions.width), Int(frame.dimensions.height))
        guard let picture = isOpen ? Self.picture(in: frame, width, height) : blackness(width, height) else { return }
        sender.capture(picture, timeStampNs: frame.timeStampNs, rotation: frame.rotation)
    }

    private static func picture(in frame: VideoFrame, _ width: Int, _ height: Int) -> CVPixelBuffer? {
        // LiveKit crops by making a note of it: then the buffer has more than
        // the picture.
        if let whole = (frame.buffer as? CVPixelVideoBuffer)?.pixelBuffer,
           CVPixelBufferGetWidth(whole) == width, CVPixelBufferGetHeight(whole) == height { return whole }
        return frame.buffer.toI420()?.toPixelBuffer()
    }

    /// Only the thread that brings pictures comes here.
    private func blackness(_ width: Int, _ height: Int) -> CVPixelBuffer? {
        if let black, CVPixelBufferGetWidth(black) == width, CVPixelBufferGetHeight(black) == height { return black }
        guard let new = CVPixelBuffer.make(width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange) else { return nil }
        CVPixelBufferLockBaseAddress(new, [])
        // Black is 16 and 128 in this format, not zero.
        for (plane, value) in [(0, Int32(16)), (1, Int32(128))] {
            memset(CVPixelBufferGetBaseAddressOfPlane(new, plane), value, CVPixelBufferGetBytesPerRowOfPlane(new, plane) * CVPixelBufferGetHeightOfPlane(new, plane))
        }
        CVPixelBufferUnlockBaseAddress(new, [])
        black = new
        return new
    }
}

private extension CVPixelBuffer {
    static func make(_ width: Int, _ height: Int, _ format: OSType) -> CVPixelBuffer? {
        var buffer: CVPixelBuffer?
        CVPixelBufferCreate(nil, width, height, format, [kCVPixelBufferIOSurfacePropertiesKey: [String: Any]()] as CFDictionary, &buffer)
        return buffer
    }
}

#if DEBUG
/// Stands in for the camera, which the simulator doesn't have: a ball going
/// round, in colours of its own each time, so it's clear whose picture it is
/// and that it moves. The Mac app uses it when started with `-testCamera YES`.
private final class TestPicture: @unchecked Sendable {
    static var isWanted: Bool {
        #if targetEnvironment(simulator)
        true
        #else
        UserDefaults.standard.bool(forKey: "testCamera")
        #endif
    }

    private let timer = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "com.qwantarc.messenger.test-picture"))
    private let began = Date()
    private let ground = (0 ..< 3).map { _ in CGFloat.random(in: 0.1 ... 0.9) }

    init(for track: LocalVideoTrack) {
        timer.schedule(deadline: .now(), repeating: 1.0 / 15)
        timer.setEventHandler { [weak self, weak track] in
            guard let self, let capturer = track?.capturer as? BufferCapturer, let picture = draw() else { return }
            capturer.capture(picture)
        }
        timer.resume()
    }

    func stop() { timer.cancel() }

    private func draw() -> CVPixelBuffer? {
        let (width, height) = (720, 1280)
        guard let buffer = CVPixelBuffer.make(width, height, kCVPixelFormatType_32BGRA) else { return nil }
        CVPixelBufferLockBaseAddress(buffer, [])
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard let context = CGContext(
            data: CVPixelBufferGetBaseAddress(buffer), width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: CVPixelBufferGetBytesPerRow(buffer), space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        ) else { return nil }
        context.setFillColor(red: ground[0], green: ground[1], blue: ground[2], alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let turn = Date().timeIntervalSince(began) * 1.6
        context.setFillColor(red: 1 - ground[0], green: 1 - ground[1], blue: 1 - ground[2], alpha: 1)
        context.fillEllipse(in: CGRect(x: 270 + cos(turn) * 190, y: 550 + sin(turn) * 330, width: 180, height: 180))
        return buffer
    }
}
#endif
