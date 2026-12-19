import Foundation
import LiveKit

/// Silences what the microphone picks up, inside LiveKit's audio processing.
///
/// LiveKit attaches a track's encryption a moment after publishing it, and
/// again after it reconnects. Until it says the encryption works, only
/// silence goes out. Muting is done here too: LiveKit's own mute wouldn't
/// publish the track again after a lost connection.
final class MicrophoneGate: NSObject, AudioCustomProcessingDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var open = false
    private var asked = false

    func set(open: Bool) {
        lock.withLock { self.open = open }
    }

    /// Whether LiveKit runs sound through here at all.
    var works: Bool { lock.withLock { asked } }

    func audioProcessingInitialize(sampleRate _: Int, channels _: Int) {}

    func audioProcessingProcess(audioBuffer: LKAudioBuffer) {
        let isOpen = lock.withLock {
            asked = true
            return open
        }
        guard !isOpen else { return }
        for channel in 0 ..< audioBuffer.channels {
            audioBuffer.rawBuffer(forChannel: channel).update(repeating: 0, count: audioBuffer.frames)
        }
    }

    func audioProcessingRelease() {}
}
