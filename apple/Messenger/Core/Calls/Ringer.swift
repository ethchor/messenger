import AVFoundation
#if os(iOS)
import AudioToolbox
#endif

/// The ring of a call coming in, and the tone of one going out. Made here
/// rather than bundled: iOS gives apps no way to play its own ringtones.
@MainActor
final class Ringer {
    private enum Sound: Equatable { case ringing, calling(outLoud: Bool) }

    private var player: AVAudioPlayer?
    private var playing: Sound?
    private var buzzing: Task<Void, Never>?

    func ring() {
        guard playing != .ringing else { return }
        stop()
        // Two soft notes, twice, then a pause.
        play(.ringing, tone: Self.wave(seconds: 3) { t in
            guard t < 1.6 else { return 0 }
            let beat = t.truncatingRemainder(dividingBy: 0.8)
            let (note, start) = beat < 0.2 ? (784.0, 0.0) : (988.0, 0.2)
            return sin(2 * .pi * note * beat) * exp(-5 * (beat - start)) * 0.5
        })
        #if os(iOS)
        buzzing = Task {
            while !Task.isCancelled {
                AudioServicesPlaySystemSound(kSystemSoundID_Vibrate)
                try? await Task.sleep(for: .seconds(3))
            }
        }
        #endif
    }

    /// For a video call the phone isn't at an ear.
    func ringOut(outLoud: Bool) {
        guard playing != .calling(outLoud: outLoud) else { return }
        stop()
        play(.calling(outLoud: outLoud), tone: Self.wave(seconds: 4) { t in t < 1 ? sin(2 * .pi * 425 * t) * 0.12 : 0 })
    }

    func stop() {
        buzzing?.cancel()
        buzzing = nil
        player?.stop()
        player = nil
        playing = nil
    }

    private func play(_ sound: Sound, tone: Data) {
        playing = sound
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        switch sound {
        case .ringing:
            // Quiet when the phone is on silent.
            try? session.setCategory(.soloAmbient)
        case .calling(let outLoud):
            // Where the call's sound will be.
            try? session.setCategory(
                .playAndRecord, mode: outLoud ? .videoChat : .voiceChat,
                options: outLoud ? [.allowBluetoothHFP, .defaultToSpeaker] : [.allowBluetoothHFP]
            )
        }
        try? session.setActive(true)
        #endif
        player = try? AVAudioPlayer(data: tone)
        player?.numberOfLoops = -1
        player?.play()
    }

    /// A short sound as a WAV file: 16-bit, mono.
    private static func wave(seconds: Double, _ sample: (Double) -> Double) -> Data {
        let rate = 22_050
        let count = Int(seconds * Double(rate))
        var data = Data()
        func put<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: Array("RIFF".utf8)); put(UInt32(36 + count * 2)); data.append(contentsOf: Array("WAVEfmt ".utf8))
        put(UInt32(16)); put(UInt16(1)); put(UInt16(1)); put(UInt32(rate)); put(UInt32(rate * 2)); put(UInt16(2)); put(UInt16(16))
        data.append(contentsOf: Array("data".utf8)); put(UInt32(count * 2))
        for i in 0 ..< count { put(Int16(max(-1, min(1, sample(Double(i) / Double(rate)))) * 32_767)) }
        return data
    }
}
