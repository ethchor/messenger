import Foundation
import LiveKit
import os

/// A call's sound: the only code that talks to LiveKit. The core says which
/// room to be in, with what keys and with whom (`update`); this connects,
/// plays the others, and sends our microphone once told to (`startSending`).
///
/// Nothing is sent or played unencrypted:
/// - The microphone is silent until LiveKit says its encryption works
///   (`MicrophoneGate`).
/// - LiveKit leaves out decryption for a track its server calls unencrypted.
///   We don't take those, and everyone is silent until LiveKit says their
///   sound is being decrypted.
@MainActor
final class CallMediaSession {
    struct Events {
        var connected: (Bool) -> Void
        /// Someone's device left the room, or came back.
        var presence: (String, Bool) -> Void
        /// LiveKit gave up on the room.
        var roomLost: () -> Void
        /// Sound from someone can't be decrypted (or can again).
        var trouble: (Bool) -> Void
        /// Our sound can't be encrypted or sent, so none is.
        var cannotSend: () -> Void
    }

    private static let log = Logger(subsystem: "com.qwantarc.messenger", category: "CallMedia")
    private static let ring: Int32 = 16
    private static let switchAfter = Duration.seconds(1)
    private static let forgetAfter = Duration.seconds(5)
    private static let troubleAfter = Duration.seconds(5)
    private static let arrivesWithin = Duration.seconds(8)
    private static let encryptsWithin = Duration.seconds(8)

    private let events: Events
    private let gate = MicrophoneGate()
    /// Every setting is given, never left to LiveKit's default, because every
    /// device in a call must use the same ones (docs/CALLS.md, "Media keys").
    private let keys = BaseKeyProvider(options: KeyProviderOptions(
        sharedKey: false,
        ratchetSalt: Data("LKFrameEncryptionKey".utf8),
        ratchetWindowSize: 0,
        uncryptedMagicBytes: Data("LK-ROCKS".utf8),
        failureTolerance: -1,
        keyRingSize: ring,
        // Without a key a frame is dropped, never sent or played as it is.
        discardFrameWhenCryptorNotReady: true,
        keyDerivationAlgorithm: .hkdf,
        keySize: .bits256
    ))
    private let room: Room
    private let observer = RoomObserver()

    private var media: CallMedia?
    /// The token of the connection we have or are making.
    private var connectedWith: String?
    private var sending = false
    private var muted = false
    private var published = false
    /// The track of ours that LiveKit said it encrypts.
    private var encrypted: Track.Sid?
    private var undecipherable: Set<String> = []
    private var closed = false

    /// Connection changes go one at a time.
    private var lastChange: Task<Void, Never>?
    private var changes = 0
    private var switchTask: Task<Void, Never>?
    private var troubleTask: Task<Void, Never>?
    private var arrivalTask: Task<Void, Never>?
    private var encryptionTask: Task<Void, Never>?

    init(events: Events) {
        self.events = events
        room = Room(roomOptions: RoomOptions(encryptionOptions: EncryptionOptions(keyProvider: keys, encryptionType: .gcm)))
        observer.session = self
        room.add(delegate: observer)
        AudioManager.shared.capturePostProcessingDelegate = gate
        setSpeaker(false)
    }

    /// What the core says about the call now.
    func update(_ next: CallMedia) {
        guard !closed else { return }
        let previous = media
        media = next
        installKeys(from: previous, to: next)
        if next.token != connectedWith {
            connectedWith = next.token
            change { await self.connect(to: next) }
        } else {
            subscribe()
        }
    }

    /// The call is answered: our microphone goes out, unless muted.
    func startSending() {
        guard !sending, !closed else { return }
        sending = true
        change { await self.publish() }
    }

    func setMuted(_ value: Bool) {
        muted = value
        letSoundThrough()
    }

    func setSpeaker(_ on: Bool) {
        #if os(iOS)
        AudioManager.shared.isSpeakerOutputPreferred = on
        #endif
    }

    func close() {
        guard !closed else { return }
        closed = true
        gate.set(open: false)
        [switchTask, troubleTask, arrivalTask, encryptionTask].forEach { $0?.cancel() }
        let (room, gate, lastChange) = (room, gate, lastChange)
        Task {
            await lastChange?.value
            await room.disconnect()
            // Unless the next call has put its own there.
            if AudioManager.shared.capturePostProcessingDelegate === gate {
                AudioManager.shared.capturePostProcessingDelegate = nil
            }
        }
    }

    // MARK: - Connecting

    private func change(_ work: @escaping @MainActor () async -> Void) {
        let previous = lastChange
        changes += 1
        lastChange = Task {
            await previous?.value
            if !closed {
                await work()
            }
            changes -= 1
            // Losing the room during a change went unnoticed by `disconnected`.
            if changes == 0, !closed, connectedWith != nil, room.connectionState == .disconnected { lost() }
        }
    }

    private func connect(to next: CallMedia) async {
        // Something newer is waiting its turn.
        guard connectedWith == next.token else { return }
        if room.connectionState != .disconnected {
            gate.set(open: false)
            await room.disconnect()
        }
        published = false
        encrypted = nil
        do {
            // Only people the core knows are in the call get subscribed to.
            try await room.connect(url: next.url, token: next.token, connectOptions: ConnectOptions(autoSubscribe: false))
        } catch {
            Self.log.warning("couldn't connect to the call: \(String(describing: type(of: error)))")
            return
        }
        guard !closed else { return }
        events.connected(true)
        announceEveryone()
        subscribe()
        await publish()
    }

    private func lost() {
        connectedWith = nil
        published = false
        events.connected(false)
        events.roomLost()
    }

    private func announceEveryone() {
        for identity in room.remoteParticipants.keys { events.presence(identity.stringValue, true) }
    }

    private func subscribe() {
        guard let media, !closed else { return }
        let known = Set(media.others.filter { !$0.blocked }.map(\.identity))
        for (identity, participant) in room.remoteParticipants {
            for publication in participant.trackPublications.values.compactMap({ $0 as? RemoteTrackPublication }) {
                let wanted = known.contains(identity.stringValue) && publication.encryptionType != .none
                Task { try? await publication.set(subscribed: wanted) }
            }
        }
        watchArrivals()
    }

    /// Whether someone's sound we want isn't here.
    private var isMissingSound: Bool {
        guard let media else { return false }
        let known = Set(media.others.filter { !$0.blocked }.map(\.identity))
        return room.remoteParticipants.contains { identity, participant in
            known.contains(identity.stringValue)
                && participant.trackPublications.values.contains { $0.encryptionType != .none && $0.track == nil }
        }
    }

    /// Joining again after a lost network, LiveKit can get stuck without ever
    /// bringing the others' sound, and doesn't notice. A new connection does.
    private func watchArrivals() {
        arrivalTask?.cancel()
        guard isMissingSound else { return }
        arrivalTask = Task {
            try? await Task.sleep(for: Self.arrivesWithin)
            guard !Task.isCancelled, !closed, room.connectionState == .connected, isMissingSound else { return }
            Self.log.warning("their sound never came: joining again")
            lost()
        }
    }

    // MARK: - What LiveKit reports

    fileprivate func reconnecting() {
        gate.set(open: false)
        events.connected(false)
    }

    fileprivate func reconnected() {
        guard !closed else { return }
        events.connected(true)
        // Starting over, LiveKit says everyone left.
        announceEveryone()
        subscribe()
        letSoundThrough()
        if published { watchEncryption() }
    }

    fileprivate func disconnected() {
        // Our own doing, or `change` notices.
        guard !closed, changes == 0, connectedWith != nil, room.connectionState == .disconnected else { return }
        lost()
    }

    fileprivate func participant(_ identity: String, isHere: Bool) {
        guard !closed else { return }
        if !isHere {
            undecipherable.remove(identity)
            reportTrouble()
        }
        events.presence(identity, isHere)
        if isHere { subscribe() }
    }

    fileprivate func tracksChanged() { subscribe() }

    fileprivate func encryption(of publication: TrackPublication, by identity: String?, is state: E2EEState) {
        guard !closed else { return }
        let works = state == .ok || state == .key_ratcheted
        if publication is LocalTrackPublication {
            Self.log.info("sending: \(state.toString())")
            if works { encrypted = publication.sid } else if encrypted == publication.sid { encrypted = nil }
            letSoundThrough()
            return
        }
        Self.log.info("receiving: \(state.toString())")
        guard let identity else { return }
        if works {
            (publication.track as? RemoteAudioTrack)?.volume = 1
            undecipherable.remove(identity)
        } else if state != .new {
            undecipherable.insert(identity)
        }
        reportTrouble()
    }

    /// Only trouble that lasts: a frame or two may fail as keys change or
    /// someone reconnects.
    private func reportTrouble() {
        if undecipherable.isEmpty {
            troubleTask?.cancel()
            troubleTask = nil
            events.trouble(false)
        } else if troubleTask == nil {
            troubleTask = Task {
                try? await Task.sleep(for: Self.troubleAfter)
                if !Task.isCancelled { events.trouble(true) }
            }
        }
    }

    // MARK: - Sending

    private func publish() async {
        guard sending, !closed, !published, room.connectionState == .connected else { return }
        published = true
        do {
            let track = await LocalAudioTrack.createTrack()
            try await room.localParticipant.publish(
                audioTrack: track,
                options: AudioPublishOptions(encoding: AudioEncoding(maxBitrate: 32_000), dtx: true, red: true)
            )
            watchEncryption()
        } catch {
            published = false
            // A lost connection is dealt with as one.
            guard !closed, room.connectionState == .connected else { return }
            Self.log.error("couldn't send sound: \(String(describing: error))")
            events.cannotSend()
        }
    }

    private var isEncrypted: Bool {
        guard let encrypted else { return false }
        return room.localParticipant.localAudioTracks.first?.sid == encrypted
    }

    /// Opens the microphone, if its sound is sure to be encrypted.
    private func letSoundThrough() {
        gate.set(open: !closed && !muted && isEncrypted && room.connectionState == .connected)
    }

    /// Without encryption, or a way to keep the microphone silent, there's no call.
    private func watchEncryption() {
        encryptionTask?.cancel()
        encryptionTask = Task {
            try? await Task.sleep(for: Self.encryptsWithin)
            guard !Task.isCancelled, !closed, room.connectionState == .connected else { return }
            if !isEncrypted || !gate.works {
                Self.log.error("our sound isn't encrypted: ending the call")
                events.cannotSend()
            }
        }
    }

    // MARK: - Keys

    /// Takes new keys on at once, so the others' sound goes on as they
    /// switch, and sends with ours a second later, when everyone has it. The
    /// old ones are overwritten after that.
    private func installKeys(from previous: CallMedia?, to next: CallMedia) {
        let index = Int32(next.keyIndex)
        for person in next.others + [next.me] where !person.blocked {
            keys.setKey(keyData: person.key, participantId: person.identity, index: index)
        }
        guard let previous, previous.me.identity == next.me.identity else {
            switchTask?.cancel()
            keys.setCurrentKeyIndex(index)
            return
        }
        let old = Int32(previous.keyIndex)
        guard old != index else { return }
        switchTask?.cancel()
        switchTask = Task {
            try? await Task.sleep(for: Self.switchAfter)
            guard !Task.isCancelled else { return }
            keys.setCurrentKeyIndex(index)
            Self.log.info("sending with key \(index)")
        }
        let before = (previous.others + [previous.me]).filter { !$0.blocked }.map(\.identity)
        Task { [weak self] in
            try? await Task.sleep(for: Self.switchAfter + Self.forgetAfter)
            // Unless the ring has come round to it.
            guard let self, !closed, media.map({ Int32($0.keyIndex) }) != old else { return }
            for identity in before {
                let noise = Data((0 ..< 32).map { _ in UInt8.random(in: .min ... .max) })
                keys.setKey(keyData: noise, participantId: identity, index: old)
            }
        }
    }
}

/// Brings what LiveKit reports, on queues of its own, to the main thread in order.
private final class RoomObserver: NSObject, RoomDelegate, @unchecked Sendable {
    @MainActor weak var session: CallMediaSession?

    private func tell(_ what: @escaping @MainActor (CallMediaSession) -> Void) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                if let session = self.session { what(session) }
            }
        }
    }

    func roomIsReconnecting(_: Room) { tell { $0.reconnecting() } }

    func roomDidReconnect(_: Room) { tell { $0.reconnected() } }

    func room(_: Room, didDisconnectWithError _: LiveKitError?) { tell { $0.disconnected() } }

    func room(_: Room, participantDidConnect participant: RemoteParticipant) {
        guard let identity = participant.identity?.stringValue else { return }
        tell { $0.participant(identity, isHere: true) }
    }

    func room(_: Room, participantDidDisconnect participant: RemoteParticipant) {
        guard let identity = participant.identity?.stringValue else { return }
        tell { $0.participant(identity, isHere: false) }
    }

    func room(_: Room, participant _: RemoteParticipant, didPublishTrack _: RemoteTrackPublication) {
        tell { $0.tracksChanged() }
    }

    func room(_: Room, participant _: RemoteParticipant, didSubscribeTrack publication: RemoteTrackPublication) {
        // Not heard until its sound is known to be decrypted.
        (publication.track as? RemoteAudioTrack)?.volume = 0
    }

    func room(_ room: Room, trackPublication: TrackPublication, didUpdateE2EEState state: E2EEState) {
        let identity = room.remoteParticipants.first { _, participant in
            participant.trackPublications[trackPublication.sid] != nil
        }?.key.stringValue
        tell { $0.encryption(of: trackPublication, by: identity, is: state) }
    }
}
