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
    private(set) var offered = false

    /// The call changed, or went: for the window it shows in.
    @ObservationIgnored var onChange: (() -> Void)?
    @ObservationIgnored var onError: ((String) -> Void)?

    @ObservationIgnored private let core: CoreQueue
    @ObservationIgnored private var client: MessengerClient?
    @ObservationIgnored private var preparing: Task<Void, Never>?
    @ObservationIgnored private var reading: Task<Void, Never>?
    @ObservationIgnored private var nextReading: Task<Void, Never>?
    @ObservationIgnored private var session: CallMediaSession?
    @ObservationIgnored private let ringer = Ringer()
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
        #endif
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
                Task { offered = (try? await core.run { try client.serverInfo() })?.calls ?? false }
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
        stop()
        ongoing = nil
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
    /// if it isn't allowed.
    func start(_ conversationId: String, video: Bool) async {
        VoicePlayer.shared.stop()
        guard await microphoneAllowed() else {
            onError?(Self.needsMicrophone)
            return
        }
        await preparing?.value
        guard let client else { return }
        hungUp = nil
        do {
            _ = try await core.run { try client.startCall(conversationId: conversationId, video: video) }
        } catch {
            onError?(error.userMessage)
            await refresh()
            return
        }
        await refresh()
        if video { await turnCameraOn() }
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
        await act { try $0.endCall(callId: id) }
    }

    func setMuted(_ value: Bool) {
        session?.setMuted(value)
        change { $0.muted = value }
        tellTheOthers()
    }

    func setSpeaker(_ value: Bool) {
        session?.setSpeaker(value)
        change { $0.speaker = value }
        watchScreen()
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

    private static let needsMicrophone = "Calls need the microphone. Allow it for Messenger in Settings."
    private static let needsCamera = "Your camera is off. Allow it for Messenger in Settings."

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

    /// The camera as asked for, as long as the call can be seen, and all that
    /// hangs on it.
    private func followCamera() {
        guard ongoing?.isHere == true else { return }
        // A new one starts out ours.
        if !usesCamera { isCameraTaken = false }
        session?.setCamera(usesCamera)
        followVideo()
        tellTheOthers()
    }

    /// Video is looked at from a distance: sound comes from the speaker, and
    /// goes back to where it was when the last camera is off.
    private func followVideo() {
        let video = session != nil && ongoing?.hasVideo == true
        if video, speakerBeforeVideo == nil {
            speakerBeforeVideo = ongoing?.speaker
            setSpeaker(true)
        } else if !video, let before = speakerBeforeVideo {
            speakerBeforeVideo = nil
            setSpeaker(before)
        }
        if ongoing?.call.state == .calling { ringer.ringOut(outLoud: ongoing?.speaker == true) }
        watchScreen()
    }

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
        let known = ongoing?.name
        let read = try? await core.run { () -> (all: [CallView], ours: (CallView, String)?) in
            let all = try client.calls()
            let here = all.first { Self.isHere($0.state) }
            guard let call = try here ?? shownId.map({ try client.call(callId: $0) }) else { return (all, nil) }
            if call.id == shownId, let known { return (all, (call, known)) }
            let title = try client.conversations().first { $0.id == call.conversationId }?.title
            return (all, (call, title ?? call.startedBy))
        }
        // Not signed out meanwhile.
        guard self.client != nil, let read else { return }
        let without = read.all.filter { $0.state == .open || $0.state == .elsewhere }
        let elsewhere = Dictionary(without.map { ($0.conversationId, $0) }, uniquingKeysWith: { first, _ in first })
        if elsewhere != self.elsewhere { self.elsewhere = elsewhere }
        guard let (call, name) = read.ours else { return }
        guard Self.isHere(call.state) else {
            if ongoing?.isHere == true { sayGoodbye(call) }
            return
        }
        goodbye?.cancel()
        if ongoing?.call.id == call.id { take(call) } else { ongoing = OngoingCall(call: call, name: name) }
        follow(call)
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
        } else {
            if call.state != .calling { ringer.stop() }
            // Not before it's answered: connecting shows the media server
            // our address.
            MessageNotifications.shared.clearCall(call.id)
            let session = session ?? open(call.id)
            if let media = call.media { session.update(media) }
            if call.state == .active { session.startSending() }
        }
        followVideo()
    }

    private func open(_ callId: String) -> CallMediaSession {
        let session = CallMediaSession(events: events(for: callId))
        self.session = session
        Task {
            let canFlip = await CallCamera.canFlip()
            change(callId) { $0.canFlip = canFlip }
        }
        return session
    }

    /// How it ended, for a moment; then it's gone.
    private func sayGoodbye(_ call: CallView) {
        let before = ongoing?.call.state
        stop()
        change { ($0.call, $0.camera, $0.asksForCamera, $0.minimized) = (call, false, false, false) }
        // It goes on without us.
        if call.state == .open, hungUp != call.id, before != .ringing {
            onError?(before == .joining ? "Couldn't get into the call. Try again." : "You dropped out of the call. You can join again from the chat.")
        }
        let quiet = call.state != .ended || call.endReason == .replaced
        goodbye?.cancel()
        goodbye = Task {
            if !quiet { try? await Task.sleep(for: .milliseconds(1600)) }
            if !Task.isCancelled, ongoing?.call.id == call.id { ongoing = nil }
        }
    }

    private func stop() {
        session?.close()
        session = nil
        scene = CallScene()
        isCameraTaken = false
        speakerBeforeVideo = nil
        ringer.stop()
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
        let call = session == nil ? nil : ongoing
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
