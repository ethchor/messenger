import Foundation
import Observation
import os
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The call on this device, as the screens show it.
struct OngoingCall: Equatable {
    var call: CallView
    /// Who it's with, or the group it's in.
    let name: String
    var connected = false
    var muted = false
    /// Sound comes from the speaker.
    var speaker = false
    /// We want our camera on. On the iPhone it's off all the same while the call can't be seen.
    var camera = false
    /// The camera has another side to turn to.
    var canFlip = false
    /// Something of theirs can't be decrypted.
    var trouble = false
    /// Their camera went on in a voice call: shall ours?
    var asksForCamera = false
    /// What went wrong, said on the call itself, which is over everything else.
    var notice: String?
    /// Out of the way, as a small card over the app (iPhone).
    var minimized = false

    /// The call is still at this device, rather than over.
    var isHere: Bool { Calls.isHere(call.state) }

    /// Everyone else in it, except people we blocked.
    var people: [CallPerson] { others.filter { !$0.blocked } }

    /// In it too, and they hear us, though we don't hear them.
    var blocked: [String] {
        others.filter(\.blocked).map(\.username).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
    }

    /// Somebody's camera is on: it shows as a video call, for as long as one is.
    var hasVideo: Bool { camera || people.contains(where: \.camera) }

    private var others: [CallPerson] { call.media?.others ?? [] }
}

/// Calls on this device, one at a time. The core decides everything about the
/// call; this follows it with sound, pictures, ringing and a notification.
/// Without the system's own call screen so far.
@MainActor
@Observable
final class Calls {
    private(set) var ongoing: OngoingCall? {
        didSet { if ongoing != oldValue { onChange?() } }
    }

    /// Its pictures, and who's talking.
    private(set) var scene = CallScene()

    /// It's in the system's own small window over other apps (iPhone).
    private(set) var isFloating = false

    /// The app is off the screen, so its own page for the call needs no
    /// pictures (iPhone).
    private(set) var isInBackground = false

    /// Calls going on without this device, by the chat they're in: a group's
    /// we could join, or ours on another device.
    private(set) var elsewhere: [String: CallView] = [:]

    /// The server has what calls need: without it, there are no call buttons.
    /// The model says so, which asks the server.
    var offered = false

    /// The call changed, or went: for the window it shows in.
    @ObservationIgnored var onChange: (() -> Void)?
    @ObservationIgnored var onError: ((String) -> Void)?
    /// What the chat is called that a call is in, as far as the model knows.
    @ObservationIgnored var nameOfChat: ((String) -> String?)?

    @ObservationIgnored private let core: CoreQueue
    @ObservationIgnored private var client: MessengerClient?
    @ObservationIgnored private var preparing: Task<Void, Never>?
    @ObservationIgnored private var reading: Task<Void, Never>?
    @ObservationIgnored private var nextReading: Task<Void, Never>?
    @ObservationIgnored private var session: CallMediaSession?
    @ObservationIgnored private var isWarm = false
    /// A call is being started: another tap changes nothing.
    @ObservationIgnored private var isStarting = false
    /// The one being started has our camera on from the first moment.
    @ObservationIgnored private var startsWithCamera = false
    @ObservationIgnored private let ringer = Ringer()
    /// The group call we started that somebody has joined, or that nobody did
    /// for as long as it rings: no more calling sound.
    @ObservationIgnored private var rangOut: String?
    @ObservationIgnored private var ringingOut: Task<Void, Never>?
    @ObservationIgnored private var goodbye: Task<Void, Never>?
    @ObservationIgnored private var telling: Task<Void, Never>?
    /// The call we hung up ourselves, rather than fell out of.
    @ObservationIgnored private var hungUp: String?
    /// The system has our camera for now.
    @ObservationIgnored private var isCameraTaken = false
    /// What the speaker was at before there was video, which turns it on.
    @ObservationIgnored private var speakerBeforeVideo: Bool?
    #if os(macOS)
    @ObservationIgnored private var keepingAwake: NSObjectProtocol?
    #endif
    static let log = Logger(subsystem: "com.qwantarc.messenger", category: "Calls")

    init(core: CoreQueue) {
        self.core = core
        #if os(iOS)
        // iOS takes the camera away from an app that isn't on screen, unless
        // its call floats over the others. That has begun by now, if it does.
        for (name, away) in [(UIApplication.didEnterBackgroundNotification, true), (UIApplication.willEnterForegroundNotification, false)] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.isInBackground = away
                    self?.followCamera()
                }
            }
        }
        // To the ear, or away from it.
        NotificationCenter.default.addObserver(forName: UIDevice.proximityStateDidChangeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.followSound() }
        }
        #endif
    }

    /// Before the first call, when one could come or be made any moment: the
    /// page then doesn't wait for it.
    func warmUp() {
        guard !isWarm else { return }
        isWarm = true
        CallMediaSession.warmUp()
    }

    nonisolated static func isHere(_ state: CallState) -> Bool {
        state == .calling || state == .ringing || state == .joining || state == .active
    }

    /// Before any sync, when there's an account: once per launch, tidies up
    /// after a call the app was in when it stopped, and tells the chats that
    /// we take calls.
    func prepare(_ client: MessengerClient) async {
        if preparing == nil {
            self.client = client
            preparing = Task {
                do {
                    try await core.run {
                        try client.endInterruptedCalls()
                        try client.setCallsEnabled(on: true)
                    }
                } catch {
                    Self.log.error("couldn't get ready for calls: \(error.userMessage)")
                }
                await refresh()
            }
        }
        await preparing?.value
    }

    /// The account is about to leave this device: hangs up first.
    func leave() async {
        if let ongoing, ongoing.isHere, let client {
            let id = ongoing.call.id
            try? await core.run { try client.endCall(callId: id) }
        }
        forget()
    }

    func forget() {
        preparing?.cancel()
        preparing = nil
        goodbye?.cancel()
        if let id = ongoing?.call.id { MessageNotifications.shared.clearCall(id) }
        ongoing = nil
        stop()
        elsewhere = [:]
        client = nil
        offered = false
    }

    /// A sync said these calls changed.
    func changed(_ callIds: [String]) {
        if !callIds.isEmpty { Task { await refresh() } }
    }

    // MARK: - What people do

    /// Calls the other person in a chat, or everyone in a group; if a call is
    /// going on there, joins it. A video call goes ahead without our camera
    /// if it isn't allowed. The page is up, and the calling sound to hear,
    /// before the call has gone anywhere: that takes a second or more.
    func start(_ conversationId: String, video: Bool) async {
        guard !isStarting else { return }
        isStarting = true
        defer { (isStarting, startsWithCamera) = (false, false) }
        VoicePlayer.shared.stop()
        guard await microphoneAllowed() else {
            onError?(Self.needsMicrophone)
            return
        }
        await preparing?.value
        guard let client else { return }
        hungUp = nil
        startsWithCamera = video && CallCamera.isAllowedAlready
        do {
            let id = try await core.run { try client.beginCall(conversationId: conversationId, video: video) }
            await refresh()
            isStarting = false
            if video, ongoing?.camera != true { Task { await turnCameraOn() } }
            _ = try await core.run { try client.placeCall(callId: id) }
        } catch {
            onError?(error.isNetworkError ? "No connection, so the call didn't go through." : error.userMessage)
        }
        await refresh()
        sendAndFetch()
    }

    /// Answers, or joins a group's call that's ringing; with `video`, our
    /// camera goes on.
    func answer(_ callId: String, video: Bool) async {
        VoicePlayer.shared.stop()
        guard await microphoneAllowed() else {
            change(callId) { $0.notice = Self.needsMicrophone }
            return
        }
        hungUp = nil
        change(callId) { $0.notice = nil }
        await act { try $0.answerCall(callId: callId) }
        if video, ongoing?.call.id == callId { await turnCameraOn() }
    }

    /// A notification's button was pressed: answers the way we were called,
    /// or declines.
    func respond(to callId: String, answer: Bool) async {
        await preparing?.value
        guard let ongoing, ongoing.call.id == callId, ongoing.isHere else { return }
        if answer { await self.answer(callId, video: ongoing.call.video) } else { await end() }
    }

    /// Hangs up, declines, leaves or gives up, whichever the call is at.
    func end() async {
        guard let id = ongoing?.call.id, ongoing?.isHere == true else { return }
        hungUp = id
        // Quiet at once; the rest follows.
        session?.setMuted(true)
        session?.setCamera(false)
        ringer.stop()
        ringingOut?.cancel()
        rangOut = id
        await act { try $0.endCall(callId: id) }
    }

    func setMuted(_ value: Bool) {
        session?.setMuted(value)
        change { $0.muted = value }
        tellTheOthers()
    }

    func setSpeaker(_ value: Bool) {
        change { $0.speaker = value }
        watchScreen()
        followSound()
    }

    /// Turns a voice call into a video call, for our part of it. Asks for the
    /// camera first if it has to.
    func turnCameraOn() async {
        guard let id = ongoing?.call.id else { return }
        let allowed = await CallCamera.isAllowed()
        guard let ongoing, ongoing.call.id == id, ongoing.isHere else { return }
        if allowed {
            setCamera(true)
        } else {
            change { ($0.asksForCamera, $0.notice) = (false, Self.needsCamera) }
        }
    }

    func turnCameraOff() { setCamera(false) }

    private func setCamera(_ on: Bool) {
        change { ($0.camera, $0.asksForCamera, $0.notice) = (on, false, nil) }
        followCamera()
    }

    func flipCamera() { session?.flipCamera() }

    /// No, our camera stays off.
    func keepCameraOff() { change { $0.asksForCamera = false } }

    func setMinimized(_ value: Bool) {
        change { $0.minimized = value }
        watchScreen()
    }

    /// The call's window over other apps came or went. Closed there, the call
    /// goes on, but not our camera, which nobody would know is on.
    func setFloating(_ value: Bool) {
        guard value != isFloating else { return }
        isFloating = value
        followCamera()
    }

    /// The code everyone in it can read out; nil while there's none.
    func check() async -> String? {
        guard let client, let id = ongoing?.call.id else { return nil }
        return try? await core.run { try client.callCheck(callId: id) }.code
    }

    private static let needsMicrophone = "Calls need the microphone. Allow it for Qchat in Settings."
    private static let needsCamera = "Your camera is off. Allow it for Qchat in Settings."

    private func microphoneAllowed() async -> Bool {
        switch VoiceRecorder.access {
        case .allowed: true
        case .notAsked: await VoiceRecorder.requestAccess()
        case .denied: false
        }
    }

    private func act(_ work: @escaping @Sendable (MessengerClient) throws -> Void) async {
        guard let client else { return }
        do {
            try await core.run { try work(client) }
        } catch {
            Self.log.warning("a call action failed: \(error.userMessage)")
        }
        await refresh()
        sendAndFetch()
    }

    /// Tells the others what was just done here, which the screen shows
    /// already, and hears what they did.
    private func sendAndFetch() {
        guard let client else { return }
        Task {
            #if os(iOS)
            let background = BackgroundTime("Call")
            defer { background.end() }
            #endif
            try? await core.run { client.catchUp() }
            await refresh()
        }
    }

    /// Changes what the screens show, all at once; with an id, only while
    /// it's that call.
    private func change(_ callId: String? = nil, _ with: (inout OngoingCall) -> Void) {
        guard var now = ongoing, callId == nil || now.call.id == callId else { return }
        with(&now)
        if now != ongoing { ongoing = now }
    }

    // MARK: - Our camera

    private var usesCamera: Bool { ongoing?.camera == true && (!isInBackground || isFloating) }
    private var sendsCamera: Bool { usesCamera && !isCameraTaken }

    /// We're in it, or calling: not one that's only ringing here.
    private var isUnderWay: Bool { ongoing?.isHere == true && ongoing?.call.state != .ringing }

    /// The camera as asked for, as long as the call can be seen, and all that
    /// hangs on it.
    private func followCamera() {
        guard let ongoing, ongoing.isHere else { return }
        // A new one starts out ours.
        if !usesCamera { isCameraTaken = false }
        if usesCamera, isUnderWay, session == nil { open(ongoing.call.id) }
        session?.setCamera(usesCamera)
        followVideo()
        tellTheOthers()
    }

    /// Video is looked at from a distance: sound comes from the speaker, and
    /// goes back to where it was when the last camera is off.
    private func followVideo() {
        let video = isUnderWay && ongoing?.hasVideo == true
        if video, speakerBeforeVideo == nil {
            speakerBeforeVideo = ongoing?.speaker
            setSpeaker(true)
        } else if !video, let before = speakerBeforeVideo {
            speakerBeforeVideo = nil
            setSpeaker(before)
        }
        watchScreen()
        followSound()
    }

    // MARK: - What there is to hear, besides people

    /// It rings at the others', as far as we know: until someone answers, and
    /// in a group until the first one joins.
    private var isRingingOut: Bool {
        guard let ongoing, ongoing.isHere, rangOut != ongoing.call.id else { return false }
        let call = ongoing.call
        return call.state == .calling || (call.state == .active && call.isGroup && call.outgoing && ongoing.people.isEmpty)
    }

    /// Whoever isn't holding the phone to their ear wouldn't hear it there.
    private var isAtEar: Bool {
        #if os(iOS)
        ongoing?.speaker != true && UIDevice.current.proximityState
        #else
        false
        #endif
    }

    /// The calling sound, and where sound comes from.
    private func followSound() {
        guard let ongoing, isUnderWay else { return }
        let id = ongoing.call.id
        if isRingingOut {
            // Once a group's call has begun, the phone's sound is LiveKit's.
            ringer.ringOut(outLoud: ongoing.call.state == .calling ? !isAtEar : nil)
            if ringingOut == nil {
                ringingOut = Task {
                    try? await Task.sleep(for: Self.ringsFor)
                    guard !Task.isCancelled else { return }
                    rangOut = id
                    followSound()
                }
            }
        } else {
            if ongoing.call.state != .calling { rangOut = id }
            ringer.stop()
            ringingOut?.cancel()
            ringingOut = nil
        }
        session?.setSpeaker(ongoing.speaker || (isRingingOut && !isAtEar))
    }

    /// As long as it rings at the others' (docs/CALLS.md).
    private static let ringsFor = Duration.seconds(45)

    /// Keeps the others told whether we're muted and our camera is on.
    private func tellTheOthers() {
        // One at a time, each with what's true by then: the last one stands.
        let previous = telling
        telling = Task {
            await previous?.value
            guard let client, let ongoing, ongoing.isHere, ongoing.call.state != .ringing else { return }
            let (id, muted, camera) = (ongoing.call.id, ongoing.muted, sendsCamera)
            do {
                try await core.run { try client.setCallSending(callId: id, muted: muted, camera: camera) }
            } catch {
                Self.log.info("the others weren't told: \(error.userMessage)")
            }
            await refresh()
            // Before it's answered, there's nobody to tell.
            if ongoing.call.state != .calling { sendAndFetch() }
        }
    }

    // MARK: - Following the core

    /// One at a time. Asking during one waits for the next, with everyone
    /// else who does, so what was just done is always in it.
    private func refresh() async {
        if nextReading == nil {
            let before = reading
            nextReading = Task {
                await before?.value
                (reading, nextReading) = (nextReading, nil)
                await readCalls()
            }
        }
        await nextReading?.value
    }

    private func readCalls() async {
        guard let client else { return }
        let shownId = ongoing?.call.id
        let read = try? await core.run { () -> (all: [CallView], ours: CallView?) in
            let all = try client.calls()
            let here = all.first { Self.isHere($0.state) }
            return (all, try here ?? shownId.map { try client.call(callId: $0) })
        }
        // Not signed out meanwhile.
        guard self.client != nil, let read else { return }
        let without = read.all.filter { $0.state == .open || $0.state == .elsewhere }
        let elsewhere = Dictionary(without.map { ($0.conversationId, $0) }, uniquingKeysWith: { first, _ in first })
        if elsewhere != self.elsewhere { self.elsewhere = elsewhere }
        guard let call = read.ours else { return }
        guard Self.isHere(call.state) else {
            if ongoing?.isHere == true { sayGoodbye(call) }
            return
        }
        if ongoing?.call.id == call.id {
            take(call)
        } else {
            var next = OngoingCall(call: call, name: await name(of: call))
            goodbye?.cancel()
            if call.state != .ringing {
                next.camera = startsWithCamera
                // Theirs crossed ours: the same page, only another call.
                if let ours = ongoing, ours.isHere, ours.call.conversationId == call.conversationId {
                    (next.muted, next.camera, next.minimized) = (ours.muted, ours.camera, ours.minimized)
                    next.speaker = speakerBeforeVideo ?? ours.speaker
                }
            }
            if session != nil { stop() }
            ongoing = next
        }
        follow(call)
    }

    /// The chat it's in. The model has the list; before that's read, or for a
    /// chat that's new, the core knows.
    private func name(of call: CallView) async -> String {
        if let name = nameOfChat?(call.conversationId) { return name }
        guard let client else { return call.startedBy }
        let id = call.conversationId
        let title = try? await core.run { try client.conversations().first { $0.id == id }?.title }
        return title ?? call.startedBy
    }

    /// The same call, as it is now.
    private func take(_ now: CallView) {
        change {
            // In a call between two that had no video: a camera going on asks
            // for ours as well. In a group, that would be a lot of asking.
            let theirsWentOn = !$0.call.video && now.video && !now.isGroup && now.state == .active
            $0.call = now
            $0.asksForCamera = ($0.asksForCamera || theirsWentOn) && !$0.camera && $0.people.contains(where: \.camera)
        }
    }

    private func follow(_ call: CallView) {
        guard let ongoing else { return }
        if call.state == .ringing {
            if !call.silent { ringer.ring() }
            if !call.silent, !Self.isOnScreen { MessageNotifications.shared.showCall(ongoing) }
            warmUp()
        } else {
            MessageNotifications.shared.clearCall(call.id)
            // Not before it's answered: connecting shows the media server
            // our address.
            if let media = call.media {
                let session = session ?? open(call.id)
                session.update(media)
                if call.state == .active { session.startSending() }
            }
            if usesCamera, session == nil { followCamera() }
        }
        followVideo()
    }

    @discardableResult
    private func open(_ callId: String) -> CallMediaSession {
        let session = CallMediaSession(events: events(for: callId))
        self.session = session
        session.setMuted(ongoing?.muted == true)
        session.setSpeaker(ongoing?.speaker == true)
        session.setCamera(usesCamera)
        isWarm = true
        Task {
            let canFlip = await CallCamera.canFlip()
            change(callId) { $0.canFlip = canFlip }
        }
        return session
    }

    /// How it ended, for a moment; then it's gone.
    private func sayGoodbye(_ call: CallView) {
        let before = ongoing?.call.state
        // One that only rang here ends quietly, and so does one of ours that
        // gave way to theirs.
        let isHeard = before != .ringing && call.endReason != .replaced
        let outLoud = !isAtEar
        change { ($0.call, $0.camera, $0.asksForCamera, $0.minimized) = (call, false, false, false) }
        stop(goodbye: isHeard ? outLoud : nil)
        // It goes on without us.
        if call.state == .open, hungUp != call.id, before != .ringing {
            onError?(before == .joining ? "Couldn't get into the call. Try again." : "You dropped out of the call. You can join again from the chat.")
        }
        // What went wrong is said in the app, which the page covers.
        let quiet = call.state != .ended || call.endReason == .replaced || call.endReason == .failed
        goodbye?.cancel()
        goodbye = Task {
            if !quiet { try? await Task.sleep(for: .milliseconds(1600)) }
            if !Task.isCancelled, ongoing?.call.id == call.id { ongoing = nil }
        }
    }

    /// `goodbye`: with the two last notes, out loud or at the ear.
    private func stop(goodbye outLoud: Bool? = nil) {
        let closing = session?.close()
        session = nil
        scene = CallScene()
        isCameraTaken = false
        speakerBeforeVideo = nil
        ringingOut?.cancel()
        ringingOut = nil
        if let outLoud { ringer.sayGoodbye(outLoud: outLoud) } else { ringer.stop() }
        ringer.letGo(after: closing) { [weak self] in self?.ongoing?.isHere != true }
        if let id = ongoing?.call.id { MessageNotifications.shared.clearCall(id) }
        watchScreen()
    }

    private static var isOnScreen: Bool {
        #if os(iOS)
        UIApplication.shared.applicationState == .active
        #else
        NSApplication.shared.isActive
        #endif
    }

    /// The screen goes dark at the ear, so a cheek can't press anything; and
    /// it stays on while there's video to watch, which nobody touches.
    private func watchScreen() {
        let call = isUnderWay ? ongoing : nil
        let watching = call.map { $0.hasVideo && !$0.minimized } ?? false
        #if os(iOS)
        UIDevice.current.isProximityMonitoringEnabled = call.map { !$0.speaker && !$0.hasVideo } ?? false
        UIApplication.shared.isIdleTimerDisabled = watching
        #else
        if watching, keepingAwake == nil {
            keepingAwake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleDisplaySleepDisabled], reason: "Video call")
        } else if !watching, let activity = keepingAwake {
            ProcessInfo.processInfo.endActivity(activity)
            keepingAwake = nil
        }
        #endif
    }

    private func events(for callId: String) -> CallMediaSession.Events {
        CallMediaSession.Events(
            connected: { [weak self] on in self?.change(callId) { $0.connected = on } },
            presence: { [weak self] identity, present in
                guard let self, let client else { return }
                Task { try? await self.core.run { try client.setCallPersonPresent(callId: callId, identity: identity, present: present) } }
            },
            roomLost: { [weak self] in Task { await self?.act { try $0.callRoomLost(callId: callId) } } },
            trouble: { [weak self] on in self?.change(callId) { $0.trouble = on } },
            cannotSend: { [weak self] in
                self?.onError?("Your sound couldn't be encrypted, so the call ended.")
                Task { await self?.end() }
            },
            cameraFailed: { [weak self] in
                self?.change(callId) { ($0.camera, $0.notice) = (false, "Your camera couldn't be used, so it's off.") }
                self?.followCamera()
            },
            cameraTaken: { [weak self] taken in
                self?.isCameraTaken = taken
                self?.tellTheOthers()
            },
            scene: { [weak self] in self?.scene = $0 }
        )
    }
}
