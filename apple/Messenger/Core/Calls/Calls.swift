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
    /// Who it's with.
    let name: String
    var connected = false
    var muted = false
    var speaker = false
    /// Their sound can't be decrypted.
    var trouble = false
    /// Why it couldn't be answered. On the call itself, which is over everything else.
    var problem: String?
    /// Out of the way, as a bar over the app (iPhone).
    var minimized = false

    /// The call is still at this device, rather than over.
    var isHere: Bool { Calls.isHere(call.state) }
}

/// Calls on this device, one at a time. The core decides everything about the
/// call; this follows it with sound, ringing and a notification. Only 1:1
/// calls so far, and without the system's own call screen.
@MainActor
@Observable
final class Calls {
    private(set) var ongoing: OngoingCall? {
        didSet { if ongoing?.call.id != oldValue?.call.id { onChange?(ongoing) } }
    }

    /// The server has what calls need: without it, there are no call buttons.
    private(set) var offered = false

    /// A call appeared, or went: for the window it shows in.
    @ObservationIgnored var onChange: ((OngoingCall?) -> Void)?
    @ObservationIgnored var onError: ((String) -> Void)?

    @ObservationIgnored private let core: CoreQueue
    @ObservationIgnored private var client: MessengerClient?
    @ObservationIgnored private var preparing: Task<Void, Never>?
    @ObservationIgnored private var refreshing = false
    @ObservationIgnored private var refreshAgain = false
    @ObservationIgnored private var session: CallMediaSession?
    @ObservationIgnored private let ringer = Ringer()
    @ObservationIgnored private var goodbye: Task<Void, Never>?
    private static let log = Logger(subsystem: "com.qwantarc.messenger", category: "Calls")

    init(core: CoreQueue) {
        self.core = core
    }

    nonisolated static func isHere(_ state: CallState) -> Bool {
        state == .calling || state == .ringing || state == .active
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
        client = nil
        offered = false
    }

    /// A sync said these calls changed.
    func changed(_ callIds: [String]) {
        if !callIds.isEmpty { Task { await refresh() } }
    }

    // MARK: - What people do

    /// Calls the other person in a chat.
    func start(_ conversationId: String) async {
        VoicePlayer.shared.stop()
        guard await microphoneAllowed() else {
            onError?(Self.needsMicrophone)
            return
        }
        await preparing?.value
        guard let client else { return }
        do {
            _ = try await core.run { try client.startCall(conversationId: conversationId, video: false) }
        } catch {
            onError?(error.userMessage)
        }
        await refresh()
    }

    func answer(_ callId: String) async {
        guard await microphoneAllowed() else {
            if ongoing?.call.id == callId { ongoing?.problem = Self.needsMicrophone }
            return
        }
        ongoing?.problem = nil
        await act { try $0.answerCall(callId: callId) }
    }

    /// Hangs up, declines, or gives up, whichever the call is at.
    func end() async {
        guard let id = ongoing?.call.id, ongoing?.isHere == true else { return }
        // Quiet at once; the rest follows.
        session?.setMuted(true)
        ringer.stop()
        await act { try $0.endCall(callId: id) }
    }

    func setMuted(_ value: Bool) {
        session?.setMuted(value)
        ongoing?.muted = value
    }

    func setSpeaker(_ value: Bool) {
        session?.setSpeaker(value)
        ongoing?.speaker = value
        watchEar()
    }

    func setMinimized(_ value: Bool) { ongoing?.minimized = value }

    /// The code both can read out; nil while there's none.
    func check() async -> String? {
        guard let client, let id = ongoing?.call.id else { return nil }
        return try? await core.run { try client.callCheck(callId: id) }.code
    }

    private static let needsMicrophone = "Calls need the microphone. Allow it for Messenger in Settings."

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

    // MARK: - Following the core

    /// One at a time; asking during one asks for another.
    private func refresh() async {
        if refreshing {
            refreshAgain = true
            return
        }
        refreshing = true
        repeat {
            refreshAgain = false
            await readCall()
        } while refreshAgain
        refreshing = false
    }

    private func readCall() async {
        guard let client else { return }
        let shown = ongoing
        let shownId = shown?.call.id
        let known = shown?.name
        let read = try? await core.run { () -> (CallView, String)? in
            let here = try client.calls().first { !$0.isGroup && Self.isHere($0.state) }
            guard let call = try here ?? shownId.map({ try client.call(callId: $0) }) else { return nil }
            if call.id == shownId, let known { return (call, known) }
            let title = try client.conversations().first { $0.id == call.conversationId }?.title
            return (call, title ?? call.startedBy)
        }
        // Not signed out meanwhile.
        guard self.client != nil, let (call, name) = read ?? nil else { return }
        guard Self.isHere(call.state) else {
            if shown?.isHere == true { sayGoodbye(call) }
            return
        }
        goodbye?.cancel()
        if ongoing?.call.id == call.id {
            ongoing?.call = call
        } else {
            ongoing = OngoingCall(call: call, name: name)
        }
        follow(call)
    }

    private func follow(_ call: CallView) {
        switch call.state {
        case .ringing: if !call.silent { ringer.ring() }
        case .calling: ringer.ringOut()
        default: ringer.stop()
        }
        if call.state == .ringing {
            if !call.silent, !Self.isOnScreen, let ongoing {
                MessageNotifications.shared.showCall(call.id, from: ongoing.name)
            }
        } else {
            // Not before it's answered: connecting shows the media server
            // our address.
            MessageNotifications.shared.clearCall(call.id)
            let session = session ?? CallMediaSession(events: events(for: call.id))
            self.session = session
            if let media = call.media { session.update(media) }
            if call.state == .active { session.startSending() }
        }
        watchEar()
    }

    /// How it ended, for a moment; then it's gone.
    private func sayGoodbye(_ call: CallView) {
        stop()
        ongoing?.call = call
        ongoing?.minimized = false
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
        ringer.stop()
        if let id = ongoing?.call.id { MessageNotifications.shared.clearCall(id) }
        watchEar()
    }

    private static var isOnScreen: Bool {
        #if os(iOS)
        UIApplication.shared.applicationState == .active
        #else
        NSApplication.shared.isActive
        #endif
    }

    /// The screen goes dark at the ear, so a cheek can't press anything.
    private func watchEar() {
        #if os(iOS)
        UIDevice.current.isProximityMonitoringEnabled = session != nil && ongoing?.speaker == false
        #endif
    }

    private func events(for callId: String) -> CallMediaSession.Events {
        func change(_ with: (inout OngoingCall) -> Void) {
            guard var ongoing, ongoing.call.id == callId else { return }
            with(&ongoing)
            self.ongoing = ongoing
        }
        return CallMediaSession.Events(
            connected: { on in change { $0.connected = on } },
            presence: { [weak self] identity, present in
                guard let self, let client else { return }
                Task { try? await self.core.run { try client.setCallPersonPresent(callId: callId, identity: identity, present: present) } }
            },
            roomLost: { [weak self] in Task { await self?.act { try $0.callRoomLost(callId: callId) } } },
            trouble: { on in change { $0.trouble = on } },
            cannotSend: { [weak self] in
                self?.onError?("Your sound couldn't be encrypted, so the call ended.")
                Task { await self?.end() }
            }
        )
    }
}
