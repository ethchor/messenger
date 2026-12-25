import AudioToolbox
import AVFoundation

/// The sounds of a call: the ring of one coming in, the tone while one goes
/// out, and two falling notes when it's over. Made here rather than bundled:
/// iOS gives apps no way to play its own ringtones.
@MainActor
final class Ringer {
    private enum Sound { case ringing, calling, goodbye }

    /// Getting the phone's sound ready can take a moment, which would hold up
    /// the screen. So that's done here, one thing after the other.
    private let queue = DispatchQueue(label: "com.qwantarc.messenger.ringer", qos: .userInitiated)
    private let output = RingerOutput()
    private var playing: Sound?
    private var outLoud = false
    private var buzzing: Task<Void, Never>?

    /// Quiet when the phone is on silent.
    func ring() {
        guard playing != .ringing else { return }
        stop()
        playing = .ringing
        queue.async { [output] in output.play(Tones.ring, loops: true, at: .ringer) }
        #if os(iOS)
        buzzing = Task {
            while !Task.isCancelled {
                AudioServicesPlaySystemSound(kSystemSoundID_Vibrate)
                try? await Task.sleep(for: .seconds(3))
            }
        }
        #endif
    }

    /// While it rings at the other end. `outLoud`: from the loudspeaker rather
    /// than at the ear; nil once the call itself decides where sound goes.
    func ringOut(outLoud: Bool?) {
        if playing == .calling {
            guard let outLoud, outLoud != self.outLoud else {
                return queue.async { [output] in output.goOn() }
            }
            self.outLoud = outLoud
            queue.async { [output] in output.move(to: outLoud ? .loudspeaker : .ear) }
            return
        }
        stop()
        playing = .calling
        self.outLoud = outLoud ?? true
        queue.async { [output] in output.play(Tones.calling, loops: true, at: outLoud.map { $0 ? .loudspeaker : .ear }) }
    }

    /// The call is over: heard where the call was, or out loud when the phone
    /// isn't at an ear.
    func sayGoodbye(outLoud: Bool) {
        stop()
        playing = .goodbye
        queue.async { [output] in
            if outLoud { output.offTheEar() }
            output.play(Tones.goodbye, loops: false, at: nil, volume: outLoud ? 1 : 0.5)
        }
    }

    func stop() {
        buzzing?.cancel()
        buzzing = nil
        guard playing != nil else { return }
        playing = nil
        queue.async { [output] in output.stop() }
    }

    /// Lets go of the phone's sound once a call is over, so that music goes on
    /// where it was. `closing` is the call's own sound on its way out;
    /// `isOver` says whether there's no other call by then.
    func letGo(after closing: Task<Void, Never>?, if isOver: @escaping @MainActor () -> Bool) {
        let last = playing
        Task {
            await closing?.value
            if last == .goodbye { try? await Task.sleep(for: .seconds(Tones.goodbyeLength)) }
            guard playing == last, isOver() else { return }
            playing = nil
            queue.async { [output] in
                output.stop()
                output.letGo()
            }
        }
    }
}

/// What plays them, on the ringer's own queue only.
private final class RingerOutput: @unchecked Sendable {
    enum Place { case ringer, loudspeaker, ear }

    private var player: AVAudioPlayer?

    /// At no `place` in particular, it's wherever the phone's sound is now.
    func play(_ tone: Data, loops: Bool, at place: Place?, volume: Float = 1) {
        player = try? AVAudioPlayer(data: tone)
        player?.numberOfLoops = loops ? -1 : 0
        player?.volume = volume
        // Which starts it, too.
        if let place { move(to: place) } else { player?.play() }
    }

    func stop() {
        player?.stop()
        player = nil
    }

    /// The call took over the phone's sound, which can stop what plays.
    func goOn() {
        if let player, !player.isPlaying { player.play() }
    }

    func move(to place: Place) {
        player?.volume = place == .ear ? 0.5 : 1
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        switch place {
        case .ringer: try? session.setCategory(.soloAmbient, mode: .default)
        // Louder than in a call's own mode.
        case .loudspeaker:
            try? session.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP, .allowBluetoothA2DP])
        case .ear: try? session.setCategory(.playAndRecord, mode: .voiceChat, options: [.allowBluetoothHFP])
        }
        try? session.setActive(true)
        #endif
        goOn()
    }

    /// Headphones stay headphones.
    func offTheEar() {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        if session.currentRoute.outputs.contains(where: { $0.portType == .builtInReceiver }) {
            try? session.overrideOutputAudioPort(.speaker)
        }
        #endif
    }

    func letGo() {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        // As set in `move`, or by the call. A voice message or a video that
        // has it by now would stop.
        let isOurs = switch session.category {
        case .soloAmbient: true
        case .playAndRecord: [.voiceChat, .videoChat].contains(session.mode) || session.categoryOptions.contains(.allowBluetoothA2DP)
        default: false
        }
        if isOurs { try? session.setActive(false, options: .notifyOthersOnDeactivation) }
        #endif
    }
}

/// The app's sounds, made once, as WAV files.
enum Tones {
    /// Two soft notes, twice, then a pause.
    static let ring = wave(seconds: 3) { t in
        guard t < 1.6 else { return 0 }
        let beat = t.truncatingRemainder(dividingBy: 0.8)
        let (note, start) = beat < 0.2 ? (784.0, 0.0) : (988.0, 0.2)
        return sin(2 * .pi * note * beat) * exp(-5 * (beat - start)) * 0.5
    }

    /// What a phone line sounds like while it rings at the other end, with
    /// overtones, which a phone's small speaker carries better than the note
    /// itself.
    static let calling = wave(seconds: 4) { t in
        guard t < 1.2 else { return 0 }
        let note = sin(2 * .pi * 425 * t) + 0.45 * sin(2 * .pi * 850 * t) + 0.25 * sin(2 * .pi * 1275 * t)
        // In and out without a click.
        return note * min(1, t / 0.02, (1.2 - t) / 0.04) * 0.36
    }

    static let goodbyeLength = 0.62

    /// The ring's two notes the other way round, softly.
    static let goodbye = wave(seconds: goodbyeLength) { t in
        func note(_ pitch: Double, from start: Double) -> Double {
            let t = t - start
            guard t > 0 else { return 0 }
            return (sin(2 * .pi * pitch * t) + 0.3 * sin(4 * .pi * pitch * t)) * min(1, t / 0.008) * exp(-9 * t)
        }
        return (note(988, from: 0) + note(659, from: 0.17)) * min(1, (goodbyeLength - t) / 0.05) * 0.4
    }

    /// A message on its way: a short soft pop, going up.
    static let sent = wave(seconds: 0.12) { t in
        let length = 0.085
        guard t < length else { return 0 }
        // From 520 to 1040 Hz.
        let turns = 520 * t + 520 * t * t / (2 * length)
        return sin(2 * .pi * turns) * sin(.pi * t / length) * 0.4
    }

    /// 16-bit, mono.
    private static func wave(seconds: Double, _ sample: (Double) -> Double) -> Data {
        let rate = 44_100
        let samples = (0 ..< Int(seconds * Double(rate))).map { i in
            Int16(max(-1, min(1, sample(Double(i) / Double(rate)))) * 32_767).littleEndian
        }
        let size = samples.count * 2
        var data = Data(capacity: 44 + size)
        func put<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: Array("RIFF".utf8)); put(UInt32(36 + size)); data.append(contentsOf: Array("WAVEfmt ".utf8))
        put(UInt32(16)); put(UInt16(1)); put(UInt16(1)); put(UInt32(rate)); put(UInt32(rate * 2)); put(UInt16(2)); put(UInt16(16))
        data.append(contentsOf: Array("data".utf8)); put(UInt32(size))
        samples.withUnsafeBytes { data.append(contentsOf: $0) }
        return data
    }
}

/// The little sound as a message goes. The system plays it: it's quiet when
/// the phone is on silent, and doesn't stop anyone's music.
@MainActor
enum SentSound {
    private static let id: SystemSoundID? = {
        let file = URL.cachesDirectory.appendingPathComponent("sent.wav")
        var id: SystemSoundID = 0
        guard (try? Tones.sent.write(to: file)) != nil,
              AudioServicesCreateSystemSoundID(file as CFURL, &id) == kAudioServicesNoError else { return nil }
        return id
    }()

    static func play() {
        if let id { AudioServicesPlaySystemSound(id) }
    }
}
