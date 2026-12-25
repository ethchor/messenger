import Foundation
import LiveKit
import os

/// Somebody's camera, as LiveKit has it.
struct CallPicture: Equatable {
    let track: any Track & VideoTrack
    /// It's sure to have come encrypted. Until then it isn't shown.
    var isReadable = true

    static func == (a: CallPicture, b: CallPicture) -> Bool { a.track === b.track && a.isReadable == b.isReadable }
}

/// What there is to see of a call, and who's talking.
struct CallScene: Equatable {
    /// Our own camera, while it's on.
    var own: CallPicture?
    /// It faces us, so we see ourselves as in a mirror.
    var isMirrored = true
    /// The others' cameras, by their device's name in the room.
    var others: [String: CallPicture] = [:]
    /// Whose voice is heard, by the same names; ours too.
    var speaking: Set<String> = []
    /// Which of the others talks, or did last.
    var talker: String?
}

/// A call's sound and picture: the only code that talks to LiveKit. The core
/// says which room to be in, with what keys and with whom (`update`); this
/// connects, plays and shows the others, and sends our microphone and camera
/// once told to (`startSending`).
///
/// Nothing is sent, played or shown unencrypted:
/// - The microphone is silent and the camera black until LiveKit says their
///   encryption works (`MicrophoneGate`, `CallCamera`).
/// - LiveKit leaves out decryption for a track its server calls unencrypted.
///   We don't take those, and everyone is silent and unseen until LiveKit
///   says that what they send is being decrypted.
/// - The camera goes out in one format only, so that what's checked here is
///   all that leaves. So `dynacast` stays off, though it would save making
///   sizes nobody watches.
@MainActor
final class CallMediaSession {
    struct Events {
        var connected: (Bool) -> Void
        /// Someone's device left the room, or came back.
        var presence: (String, Bool) -> Void
        /// LiveKit gave up on the room.
        var roomLost: () -> Void
        /// Something from someone can't be decrypted (or can again).
        var trouble: (Bool) -> Void
        /// Our sound can't be encrypted or sent, so none is.
        var cannotSend: () -> Void
        /// Our camera can't be used, or its picture can't be encrypted: it's off.
        var cameraFailed: () -> Void
        /// The system took our camera for now, or gave it back.
        var cameraTaken: (Bool) -> Void
        /// What there is to see changed.
        var scene: (CallScene) -> Void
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
    private var microphone: LocalAudioTrack?
    private var cameraWanted = false
    private var camera: CallCamera?
    private var scene = CallScene() {
        didSet { if scene != oldValue { events.scene(scene) } }
    }

    /// The tracks of ours that LiveKit said it encrypts, and those of others
    /// it decrypts, or can't.
    private var encrypted: Set<Track.Sid> = []
    private var decrypted: Set<Track.Sid> = []
    private var undecipherable: Set<Track.Sid> = []
    private var closed = false

    /// Connection changes go one at a time.
    private var lastChange: Task<Void, Never>?
    private var changes = 0
    private var cameraTask: Task<Void, Never>?
    private var switchTask: Task<Void, Never>?
    private var troubleTask: Task<Void, Never>?
    private var arrivalTask: Task<Void, Never>?
    private var encryptionTask: Task<Void, Never>?

    init(events: Events) {
        self.events = events
        room = Room(roomOptions: RoomOptions(
            // Each picture comes in the size it's shown at, and only while it's shown.
            adaptiveStream: true,
            // Never on: see above.
            dynacast: false,
            // `Calls` turns the camera off when the call can't be seen, and tells the others.
            suspendLocalVideoTracksInBackground: false,
            encryptionOptions: EncryptionOptions(keyProvider: keys, encryptionType: .gcm)
        ))
        observer.session = self
        room.add(delegate: observer)
        AudioManager.shared.capturePostProcessingDelegate = gate
        #if os(iOS)
        // `Calls` lets go of the phone's sound: after the call's last note.
        AudioManager.shared.audioSession.isAutomaticDeactivationEnabled = false
        #endif
    }

    /// The first call would otherwise wait for LiveKit to get ready.
    static func warmUp() {
        Task.detached(priority: .utility) {
            LiveKitSDK.prepare()
            AudioManager.prepare()
        }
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
            showPictures()
        }
    }

    /// We're in the call: our microphone goes out, unless muted, and our camera, if it's on.
    func startSending() {
        guard !sending, !closed else { return }
        sending = true
        change { await self.publish() }
    }

    func setMuted(_ value: Bool) {
        muted = value
        letThrough()
    }

    /// Turns our camera on or off. We see ourselves at once; the others do
    /// once we're in the call and the picture is sure to be encrypted.
    func setCamera(_ on: Bool) {
        guard !closed, on != cameraWanted else { return }
        cameraWanted = on
        let previous = cameraTask
        cameraTask = Task {
            await previous?.value
            await followCamera()
        }
    }

    func flipCamera() {
        guard let camera else { return }
        Task {
            await camera.flip()
            if self.camera === camera { scene.isMirrored = camera.isFront }
        }
    }

    func setSpeaker(_ on: Bool) {
        #if os(iOS)
        AudioManager.shared.isSpeakerOutputPreferred = on
        #endif
    }

    /// Silent at once. What's returned is done when the room is left.
    @discardableResult
    func close() -> Task<Void, Never>? {
        guard !closed else { return nil }
        closed = true
        gate.set(open: false)
        for participant in room.remoteParticipants.values {
            participant.audioTracks.forEach { ($0.track as? RemoteAudioTrack)?.volume = 0 }
        }
        [switchTask, troubleTask, arrivalTask, encryptionTask].forEach { $0?.cancel() }
        let (room, gate, camera, cameraTask, lastChange) = (room, gate, camera, cameraTask, lastChange)
        camera?.set(open: false)
        self.camera = nil
        return Task {
            // The light goes out first.
            await camera?.close()
            await cameraTask?.value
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
            hold()
            await room.disconnect()
        }
        microphone = nil
        encrypted = []
        decrypted = []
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
        showPictures()
        await publish()
    }

    private func lost() {
        connectedWith = nil
        hold()
        events.connected(false)
        events.roomLost()
    }

    private func announceEveryone() {
        for identity in room.remoteParticipants.keys { events.presence(identity.stringValue, true) }
    }

    /// Whom we hear and see: those the core says are in the call, except
    /// people we blocked.
    private var known: Set<String> { Set((media?.others ?? []).filter { !$0.blocked }.map(\.identity)) }

    private func subscribe() {
        guard !closed else { return }
        let known = known
        for (identity, participant) in room.remoteParticipants {
            for publication in participant.trackPublications.values.compactMap({ $0 as? RemoteTrackPublication }) {
                let wanted = known.contains(identity.stringValue) && publication.encryptionType != .none
                Task { try? await publication.set(subscribed: wanted) }
            }
        }
        watchArrivals()
    }

    /// The cameras we have, from what LiveKit has of everyone now.
    private func showPictures() {
        guard !closed else { return }
        // LiveKit doesn't always say that a track went.
        let here = Set(room.remoteParticipants.values.flatMap(\.trackPublications.keys))
        decrypted.formIntersection(here)
        undecipherable.formIntersection(here)
        reportTrouble()
        let known = known
        var others: [String: CallPicture] = [:]
        for (identity, participant) in room.remoteParticipants where known.contains(identity.stringValue) {
            for publication in participant.trackPublications.values where !publication.isMuted {
                guard let track = publication.track as? RemoteVideoTrack else { continue }
                others[identity.stringValue] = CallPicture(track: track, isReadable: decrypted.contains(publication.sid))
            }
        }
        scene.others = others
    }

    /// Whether someone's sound or picture we want isn't here.
    private var isMissingMedia: Bool {
        let known = known
        return room.remoteParticipants.contains { identity, participant in
            known.contains(identity.stringValue)
                && participant.trackPublications.values.contains { $0.encryptionType != .none && $0.track == nil }
        }
    }

    /// Joining again after a lost network, LiveKit can get stuck without ever
    /// bringing the others' sound, and doesn't notice. A new connection does.
    private func watchArrivals() {
        arrivalTask?.cancel()
        guard isMissingMedia else { return }
        arrivalTask = Task {
            try? await Task.sleep(for: Self.arrivesWithin)
            guard !Task.isCancelled, !closed, room.connectionState == .connected, isMissingMedia else { return }
            Self.log.warning("something of theirs never came: joining again")
            lost()
        }
    }

    // MARK: - What LiveKit reports

    fileprivate func reconnecting() {
        hold()
        events.connected(false)
    }

    fileprivate func reconnected() {
        guard !closed else { return }
        events.connected(true)
        // Starting over, LiveKit says everyone left.
        announceEveryone()
        subscribe()
        showPictures()
        letThrough()
        if microphone != nil { watchEncryption() }
    }

    fileprivate func disconnected() {
        // Our own doing, or `change` notices.
        guard !closed, changes == 0, connectedWith != nil, room.connectionState == .disconnected else { return }
        lost()
    }

    fileprivate func participant(_ identity: String, isHere: Bool) {
        guard !closed else { return }
        events.presence(identity, isHere)
        if isHere { subscribe() } else { showPictures() }
    }

    fileprivate func tracksChanged() {
        subscribe()
        showPictures()
    }

    fileprivate func trackWent(_ sid: Track.Sid) {
        undecipherable.remove(sid)
        decrypted.remove(sid)
        showPictures()
    }

    /// The loudest comes first.
    fileprivate func speaking(_ identities: [String]) {
        guard !closed else { return }
        var next = scene
        next.speaking = Set(identities)
        if next.talker.map(identities.contains) != true {
            next.talker = identities.first(where: known.contains) ?? next.talker
        }
        scene = next
    }

    fileprivate func encryption(of publication: TrackPublication, is state: E2EEState) {
        guard !closed else { return }
        let works = state == .ok || state == .key_ratcheted
        let kind = publication.kind == .video ? "video" : "audio"
        if publication is LocalTrackPublication {
            Self.log.notice("sending \(kind, privacy: .public): \(state.toString(), privacy: .public)")
            if works { encrypted.insert(publication.sid) } else { encrypted.remove(publication.sid) }
            letThrough()
            return
        }
        Self.log.notice("receiving \(kind, privacy: .public): \(state.toString(), privacy: .public)")
        if works {
            (publication.track as? RemoteAudioTrack)?.volume = 1
            undecipherable.remove(publication.sid)
            decrypted.insert(publication.sid)
            showPictures()
        } else if state != .new {
            undecipherable.insert(publication.sid)
        }
        reportTrouble()
    }

    /// Only trouble that lasts: a frame or two may fail as keys change or
    /// someone reconnects.
    private func reportTrouble() {
        if undecipherable.isEmpty {
            guard let task = troubleTask else { return }
            task.cancel()
            troubleTask = nil
            events.trouble(false)
        } else if troubleTask == nil {
            troubleTask = Task {
                try? await Task.sleep(for: Self.troubleAfter)
                if !Task.isCancelled { events.trouble(true) }
            }
        }
    }

    // MARK: - Our camera

    private func followCamera() async {
        if cameraWanted, camera == nil, !closed {
            do {
                let new = try await CallCamera()
                guard cameraWanted, !closed else { return await new.close() }
                camera = new
                scene.own = CallPicture(track: new.preview)
                scene.isMirrored = new.isFront
                new.onTaken = { [weak self, weak new] taken in
                    guard let self, let new, self.camera === new else { return }
                    self.camera(new, isTaken: taken)
                }
                change { await self.publish() }
            } catch {
                Self.log.error("couldn't open the camera: \(String(describing: error), privacy: .public)")
                cameraFailed()
            }
        } else if !cameraWanted, let old = camera {
            camera = nil
            scene.own = nil
            // The light goes out first.
            await old.close()
            change { await self.unpublish(old) }
        }
    }

    /// While the system has it, it isn't sent at all: the others would only
    /// look at its last picture.
    private func camera(_ camera: CallCamera, isTaken: Bool) {
        guard !closed else { return }
        Self.log.notice("the system \(isTaken ? "took the camera" : "gave the camera back", privacy: .public)")
        scene.own = isTaken ? nil : CallPicture(track: camera.preview)
        events.cameraTaken(isTaken)
        change { isTaken ? await self.unpublish(camera) : await self.publish() }
    }

    private func unpublish(_ camera: CallCamera) async {
        guard let publication = publication(of: camera.outgoing) else { return }
        try? await room.localParticipant.unpublish(publication: publication)
    }

    private func cameraFailed() {
        guard !closed else { return }
        setCamera(false)
        events.cameraFailed()
    }

    // MARK: - Sending

    private func publish() async {
        guard sending, !closed, room.connectionState == .connected else { return }
        await publishMicrophone()
        await publishCamera()
    }

    private func publishMicrophone() async {
        guard microphone == nil else { return }
        let track = await LocalAudioTrack.createTrack()
        microphone = track
        do {
            try await room.localParticipant.publish(
                audioTrack: track,
                options: AudioPublishOptions(encoding: AudioEncoding(maxBitrate: 32_000), dtx: true, red: true)
            )
            watchEncryption()
        } catch {
            microphone = nil
            // A lost connection is dealt with as one.
            guard !closed, room.connectionState == .connected else { return }
            Self.log.error("couldn't send sound: \(String(describing: error))")
            events.cannotSend()
        }
    }

    private func publishCamera() async {
        guard !closed, let camera, !camera.isTaken, publication(of: camera.outgoing) == nil else { return }
        do {
            try await room.localParticipant.publish(
                videoTrack: camera.outgoing,
                options: VideoPublishOptions(
                    encoding: VideoParameters.presetH720_169.encoding,
                    simulcast: true,
                    // All are made all the time, so no more than it takes.
                    simulcastLayers: [.presetH180_169, .presetH360_169],
                    preferredCodec: .vp8,
                    preferredBackupCodec: nil
                )
            )
            // Turned off meanwhile, or taken.
            guard self.camera === camera, !camera.isTaken else { return await unpublish(camera) }
            watchEncryption()
        } catch {
            guard !closed, room.connectionState == .connected, self.camera === camera, !camera.isTaken else { return }
            Self.log.error("couldn't send the camera: \(String(describing: error))")
            cameraFailed()
        }
    }

    private func publication(of track: Track) -> LocalTrackPublication? {
        room.localParticipant.trackPublications.values.first { $0.track === track } as? LocalTrackPublication
    }

    private func isEncrypted(_ track: Track?) -> Bool {
        guard let track, let publication = publication(of: track) else { return false }
        return encrypted.contains(publication.sid)
    }

    /// Nothing goes out: silence, and black.
    private func hold() {
        gate.set(open: false)
        camera?.set(open: false)
    }

    /// Lets our sound and picture out, if they're sure to be encrypted.
    private func letThrough() {
        guard !closed, room.connectionState == .connected else { return hold() }
        gate.set(open: !muted && isEncrypted(microphone))
        camera?.set(open: isEncrypted(camera?.outgoing))
    }

    /// Without encryption, or a way to keep the microphone silent, there's no
    /// call; and without it for the picture, no camera.
    private func watchEncryption() {
        encryptionTask?.cancel()
        encryptionTask = Task {
            try? await Task.sleep(for: Self.encryptsWithin)
            guard !Task.isCancelled, !closed, room.connectionState == .connected else { return }
            if !isEncrypted(microphone) || !gate.works {
                Self.log.error("our sound isn't encrypted: ending the call")
                events.cannotSend()
            } else if let camera, publication(of: camera.outgoing) != nil, !isEncrypted(camera.outgoing) {
                Self.log.error("our picture isn't encrypted: turning the camera off")
                cameraFailed()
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
            Self.log.notice("sending with key \(index)")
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
        tell { $0.tracksChanged() }
    }

    func room(_: Room, participant _: RemoteParticipant, didUnsubscribeTrack publication: RemoteTrackPublication) {
        tell { $0.trackWent(publication.sid) }
    }

    func room(_: Room, participant _: RemoteParticipant, didUnpublishTrack publication: RemoteTrackPublication) {
        tell { $0.trackWent(publication.sid) }
    }

    func room(_: Room, participant _: Participant, trackPublication _: TrackPublication, didUpdateIsMuted _: Bool) {
        tell { $0.tracksChanged() }
    }

    func room(_: Room, didUpdateSpeakingParticipants participants: [Participant]) {
        let identities = participants.compactMap { $0.identity?.stringValue }
        tell { $0.speaking(identities) }
    }

    func room(_: Room, trackPublication: TrackPublication, didUpdateE2EEState state: E2EEState) {
        tell { $0.encryption(of: trackPublication, is: state) }
    }
}
