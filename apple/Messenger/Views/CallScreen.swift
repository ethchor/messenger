import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Where a call shows: on the iPhone, a window above the app's own, so it's
/// over open sheets and the app lock too (it gives away no chats), and once
/// someone leaves the app, a small one over the others; on the Mac, a small
/// window of its own, there even with the main one closed.
@MainActor
final class CallWindow {
    private let model: AppModel
    private let appearance: Appearance

    init(model: AppModel, appearance: Appearance) {
        self.model = model
        self.appearance = appearance
        model.calls.onChange = { [weak self] in self?.follow() }
        follow()
    }

    private func content(cardMoved: @escaping (CGRect) -> Void = { _ in }) -> some View {
        CallScreen(cardMoved: cardMoved)
            .appType()
            .environment(model)
            .environment(appearance)
            .environment(\.colorScheme, .dark)
    }

    #if os(iOS)
    private var window: CallUIWindow?
    private var floating: FloatingCall?

    private func follow() {
        let ongoing = model.calls.ongoing
        // One that's still ringing here, or over, doesn't come along.
        let comesAlong = ongoing.map { $0.isHere && $0.call.state != .ringing } ?? false
        if !comesAlong {
            floating?.close()
            floating = nil
        }
        guard let ongoing else {
            window?.isHidden = true
            window = nil
            return
        }
        if window == nil { window = open() }
        window?.isPutAway = ongoing.minimized
        if comesAlong, floating == nil, let page = window?.rootViewController?.view {
            floating = FloatingCall(over: page, model: model, appearance: appearance)
        }
    }

    private func open() -> CallUIWindow? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else { return nil }
        scene.windows.forEach { $0.endEditing(true) }
        let window = CallUIWindow(windowScene: scene)
        window.windowLevel = .normal + 1
        window.overrideUserInterfaceStyle = .dark
        let controller = UIHostingController(rootView: content { [weak window] in window?.card = $0 })
        controller.view.backgroundColor = .clear
        window.rootViewController = controller
        window.isHidden = false
        return window
    }
    #else
    private var panel: NSPanel?
    private var isWide = false

    private func follow() {
        guard let ongoing = model.calls.ongoing else {
            panel?.close()
            panel = nil
            return
        }
        let panel = panel ?? open()
        self.panel = panel
        // Pictures take more room than a name.
        let wide = ongoing.isHere && ongoing.call.state != .ringing && (ongoing.hasVideo || ongoing.call.isGroup)
        guard wide != isWide else { return }
        isWide = wide
        let size = Self.size(wide: wide)
        var frame = panel.frame
        frame = NSRect(x: frame.midX - size.width / 2, y: frame.midY - size.height / 2, width: size.width, height: size.height)
        if let screen = (panel.screen ?? .main)?.visibleFrame {
            frame.origin.x = min(max(frame.minX, screen.minX), screen.maxX - frame.width)
            frame.origin.y = min(max(frame.minY, screen.minY), screen.maxY - frame.height)
        }
        panel.setFrame(frame, display: true, animate: true)
    }

    private static func size(wide: Bool) -> NSSize { wide ? NSSize(width: 760, height: 580) : NSSize(width: 340, height: 520) }

    private func open() -> NSPanel {
        let panel = NSPanel(
            contentRect: NSRect(origin: .zero, size: Self.size(wide: false)),
            styleMask: [.titled, .resizable, .fullSizeContentView, .nonactivatingPanel],
            backing: .buffered, defer: false
        )
        isWide = false
        panel.title = "Call"
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        for button in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] { panel.standardWindowButton(button)?.isHidden = true }
        panel.contentMinSize = NSSize(width: 340, height: 460)
        panel.isMovableByWindowBackground = true
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.appearance = NSAppearance(named: .darkAqua)
        panel.contentView = NSHostingView(rootView: content())
        panel.center()
        panel.orderFrontRegardless()
        return panel
    }
    #endif
}

#if os(iOS)
/// While the call is put away, touches go through to the app, except on the
/// call's card.
private final class CallUIWindow: UIWindow {
    var card = CGRect.zero
    var isPutAway = false {
        didSet {
            // The status bar is the app's again.
            overrideUserInterfaceStyle = isPutAway ? .unspecified : .dark
            accessibilityViewIsModal = !isPutAway
        }
    }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        isPutAway && !card.contains(point) ? nil : super.hitTest(point, with: event)
    }
}
#endif

struct CallScreen: View {
    @Environment(AppModel.self) private var model
    /// Told where the call's card is, once it's put away.
    var cardMoved: (CGRect) -> Void = { _ in }

    var body: some View {
        let calls = model.calls
        let scene = calls.isInBackground ? CallScene() : calls.scene
        ZStack {
            if let ongoing = calls.ongoing {
                if ongoing.minimized {
                    CallCard(ongoing: ongoing, scene: scene, moved: cardMoved).transition(.opacity)
                } else {
                    WholeCall(ongoing: ongoing, scene: scene).transition(.opacity)
                }
            }
        }
        .animation(.easeOut(duration: 0.2), value: calls.ongoing?.minimized)
    }
}

private struct WholeCall: View {
    let ongoing: OngoingCall
    let scene: CallScene

    private enum Look { case ringing, voice, video, group }

    private var look: Look {
        if ongoing.call.state == .ringing { return .ringing }
        guard ongoing.isHere else { return .voice }
        return ongoing.call.isGroup ? .group : ongoing.hasVideo ? .video : .voice
    }

    var body: some View {
        ZStack {
            switch look {
            case .ringing: RingingCall(ongoing: ongoing).transition(.opacity)
            case .voice: VoiceCall(ongoing: ongoing).transition(.opacity)
            case .video: VideoCall(ongoing: ongoing, scene: scene).transition(.opacity)
            case .group: GroupCall(ongoing: ongoing, scene: scene).transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(.easeOut(duration: 0.25), value: look)
        .background { HomeGround().ignoresSafeArea() }
    }
}

// MARK: - Ringing, and a call with only sound

private struct RingingCall: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall

    var body: some View {
        let (calls, call) = (model.calls, ongoing.call)
        VStack(spacing: 0) {
            Who(ongoing: ongoing) { Notices(ongoing: ongoing).padding(.top, 8) }
            Buttons {
                CallButton(label: call.isGroup ? "Not now" : "Decline", symbol: "phone.down.fill", ground: hangUpRed, tint: .white, size: 72) {
                    Task { await calls.end() }
                }
                if call.video {
                    CallButton(label: "Voice only", symbol: "phone.fill", ground: Palette.surface, tint: Palette.text, size: 72) {
                        Task { await calls.answer(call.id, video: false) }
                    }
                }
                CallButton(label: call.isGroup ? "Join" : "Answer", symbol: call.video ? "video.fill" : "phone.fill", ground: Palette.green, tint: Palette.ink, size: 72) {
                    Task { await calls.answer(call.id, video: call.video) }
                }
            }
        }
    }
}

private struct VoiceCall: View {
    let ongoing: OngoingCall

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                #if os(iOS)
                if ongoing.isHere { PutAwayButton() }
                #endif
                Spacer()
            }
            .frame(height: 46)
            .padding(16)
            Who(ongoing: ongoing) {
                Notices(ongoing: ongoing).padding(.top, 8)
                if ongoing.call.state == .active { CallCheck(keyIndex: ongoing.call.media?.keyIndex).padding(.top, 12) }
            }
            if ongoing.isHere { Controls(ongoing: ongoing) } else { Color.clear.frame(height: 124) }
        }
    }
}

/// Who a call is with: the group, or the person.
struct CallAvatar: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall
    let size: CGFloat

    var body: some View {
        if ongoing.call.isGroup, let group = model.conversations.first(where: { $0.id == ongoing.call.conversationId }) {
            Avatar(chat: group, size: size, stamp: true)
        } else {
            Avatar(title: ongoing.name, size: size, stamp: true)
        }
    }
}

/// Their face, their name, and what's happening.
private struct Who<More: View>: View {
    let ongoing: OngoingCall
    @ViewBuilder let more: More

    var body: some View {
        GeometryReader { space in
            ScrollView {
                VStack(spacing: 8) {
                    CallAvatar(ongoing: ongoing, size: 132)
                        .padding(.bottom, 14)
                        .accessibilityHidden(true)
                    Text(ongoing.name)
                        .font(.display(34))
                        .displayTracking(34)
                        .foregroundStyle(Palette.text)
                        .lineLimit(2)
                        .accessibilityAddTraits(.isHeader)
                    ongoing.fullStatus
                        .font(.system(size: 17))
                        .foregroundStyle(Palette.secondary)
                        .accessibilityAddTraits(.updatesFrequently)
                    more
                }
                .multilineTextAlignment(.center)
                .padding(.horizontal, 24)
                .frame(maxWidth: .infinity, minHeight: space.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }
}

extension OngoingCall {
    /// What's happening: a timer once you're talking.
    var status: Text {
        switch call.state {
        case .calling: return Text("Calling…")
        case .ringing:
            if call.isGroup { return Text("\(call.startedBy) started a \(call.video ? "video call" : "call")") }
            return Text(call.video ? "wants to video call" : "is calling you")
        case .joining: return Text("Joining…")
        case .active: return connected ? length : Text("Connecting…")
        case .elsewhere: return Text("Answered on another device")
        default: break
        }
        switch call.endReason {
        case .declined: return Text("Declined")
        case .busy: return Text("On another call")
        case .noAnswer: return Text("No answer")
        case .missed: return Text("Missed")
        default: return Text("Call ended")
        }
    }

    /// The same, and in a call between two, that they've muted: why there's
    /// nothing to hear.
    var fullStatus: Text {
        let muted = call.state == .active && connected && !call.isGroup && people.first?.muted == true
        return muted ? Text("\(status) · They're muted") : status
    }

    /// "0:42", ticking.
    private var length: Text {
        let start = call.answeredAtMs.map { Date(timeIntervalSince1970: Double($0) / 1000) } ?? .now
        return Text(timerInterval: start ... start.addingTimeInterval(24 * 3600), countsDown: false).monospacedDigit()
    }
}

// MARK: - A video call between two

/// Them over the whole screen, and us in a corner. What else there is goes
/// away while you watch; a tap, or the mouse, brings it back.
private struct VideoCall: View {
    let ongoing: OngoingCall
    let scene: CallScene
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    @State private var isShown = true
    @State private var isChecking = false
    /// When the mouse last moved.
    @State private var stirred = Date.distantPast

    var body: some View {
        let theirs = ongoing.people.lazy.compactMap { scene.others[$0.identity] }.first
        // Nobody to look at yet but ourselves.
        let isAlone = ongoing.call.state == .calling && scene.own != nil
        let picture = isAlone ? scene.own : theirs
        let isSeen = picture?.isReadable == true
        // VoiceOver can't find what isn't there.
        let hides = isSeen && !isAlone && !ongoing.asksForCamera && !isChecking && !voiceOver
        let shows = isShown || !hides
        ZStack {
            if !isSeen { Who(ongoing: ongoing) {} }
            if let picture { CallVideo(picture: picture, isMirrored: isAlone && scene.isMirrored, keepsMost: true).ignoresSafeArea() }
            Color.clear.contentShape(Rectangle()).onTapGesture { isShown = !shows }.accessibilityHidden(true)
            if let own = scene.own, !isAlone {
                Floating(
                    width: 108, height: 156, radius: 20, label: "You",
                    margins: shows ? EdgeInsets(top: 84, leading: 14, bottom: 168, trailing: 14) : EdgeInsets(top: 14, leading: 14, bottom: 14, trailing: 14),
                    action: { isShown = !shows }
                ) { CallVideo(picture: own, isMirrored: scene.isMirrored) }
            }
            VStack(spacing: 0) {
                if shows {
                    TopBar(ongoing: ongoing, isChecking: $isChecking, isNamed: isSeen)
                        .padding(.bottom, 36)
                        .background { if isSeen { Shade(from: .top).ignoresSafeArea() } }
                        .transition(.opacity)
                }
                Spacer(minLength: 0)
                if shows {
                    VStack(spacing: 0) {
                        Notices(ongoing: ongoing).padding(.horizontal, 24).padding(.vertical, 8)
                        Controls(ongoing: ongoing)
                    }
                    .padding(.top, 36)
                    .background { if isSeen { Shade(from: .bottom).ignoresSafeArea() } }
                    .transition(.opacity)
                }
            }
        }
        .animation(.easeOut(duration: 0.2), value: shows)
        #if os(macOS)
        .onContinuousHover { phase in
            guard case .active = phase, !isShown || stirred.timeIntervalSinceNow < -1 else { return }
            (isShown, stirred) = (true, .now)
        }
        #endif
        .task(id: Watching(hides: hides, isShown: isShown, used: [ongoing.muted, ongoing.speaker, ongoing.camera], stirred: stirred)) {
            guard hides else { return isShown = true }
            guard isShown else { return }
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { isShown = false }
        }
    }

    /// The five seconds start over when one of these changes.
    private struct Watching: Equatable { let hides, isShown: Bool, used: [Bool], stirred: Date }
}

/// Dark enough to read white on, whatever the picture; it fades past the text.
private struct Shade: View {
    let from: UnitPoint

    var body: some View {
        LinearGradient(
            stops: [.init(color: .black.opacity(0.7), location: 0), .init(color: .black.opacity(0.5), location: 0.65), .init(color: .clear, location: 1)],
            startPoint: from, endPoint: from == .top ? .bottom : .top
        )
        .allowsHitTesting(false)
    }
}

/// The name, and the way out of the call's screen.
private struct TopBar: View {
    let ongoing: OngoingCall
    @Binding var isChecking: Bool
    var isNamed = true
    var detail: String?

    var body: some View {
        VStack(spacing: 10) {
            HStack(spacing: 10) {
                #if os(iOS)
                PutAwayButton()
                #else
                Color.clear.frame(width: 46, height: 46)
                #endif
                VStack(spacing: 2) {
                    if isNamed {
                        Text(ongoing.name)
                            .font(.display(19))
                            .foregroundStyle(Palette.text)
                            .accessibilityAddTraits(.isHeader)
                        (detail.map { Text("\($0) · \(ongoing.status)") } ?? ongoing.fullStatus)
                            .font(.system(size: 13.5))
                            .foregroundStyle(Palette.text.opacity(0.8))
                            .accessibilityAddTraits(.updatesFrequently)
                    }
                }
                .lineLimit(1)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                if ongoing.call.state == .active {
                    RoundButton(systemImage: "lock.fill", label: "End-to-end encrypted: check the call") { isChecking.toggle() }
                } else {
                    Color.clear.frame(width: 46, height: 46)
                }
            }
            if isChecking, ongoing.call.state == .active {
                CallCheck(keyIndex: ongoing.call.media?.keyIndex, staysOpen: true)
                    .background(Palette.home, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .transition(.opacity)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .animation(.easeOut(duration: 0.2), value: isChecking)
    }
}

// MARK: - A group's call

private struct Tile: Identifiable {
    let id: String
    let name: String
    var picture: CallPicture?
    var isMirrored = false
    var isMuted = false
    var isSpeaking = false
    var isMe = false
}

/// Everyone in it, in tiles as big as fit.
private struct GroupCall: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall
    let scene: CallScene
    @State private var isChecking = false

    private var tiles: [Tile] {
        let me = ongoing.call.media?.me.identity
        return ongoing.people.map {
            Tile(id: $0.identity, name: $0.username, picture: scene.others[$0.identity], isMuted: $0.muted, isSpeaking: !$0.muted && scene.speaking.contains($0.identity))
        } + [Tile(
            id: "me", name: model.account?.username ?? "You", picture: scene.own, isMirrored: scene.isMirrored,
            isMuted: ongoing.muted, isSpeaking: !ongoing.muted && me.map(scene.speaking.contains) == true, isMe: true
        )]
    }

    var body: some View {
        let tiles = tiles
        let isActive = ongoing.call.state == .active
        VStack(spacing: 0) {
            TopBar(ongoing: ongoing, isChecking: $isChecking, detail: isActive && tiles.count > 1 ? "\(tiles.count) people" : nil)
            TileLayout {
                ForEach(tiles) { TileView(tile: $0, isSmall: tiles.count > 6) }
            }
            .padding(.horizontal, 12)
            .animation(.easeOut(duration: 0.25), value: tiles.map(\.id))
            if isActive, tiles.count == 1 {
                Text("Nobody else is here yet. Everyone in \(ongoing.name) can join from the chat.")
                    .font(.system(size: 14.5))
                    .foregroundStyle(Palette.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 32)
                    .padding(.top, 14)
            }
            Notices(ongoing: ongoing).padding(.horizontal, 24).padding(.top, 12)
            Controls(ongoing: ongoing)
        }
    }
}

/// Rows of tiles closest to the shape of a face: a little taller than wide.
private struct TileLayout: Layout {
    private let gap: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews _: Subviews, cache _: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in space: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        guard !subviews.isEmpty, space.width > 0, space.height > 0 else { return }
        let columns = columns(for: subviews.count, in: space.size)
        let rows = (subviews.count + columns - 1) / columns
        let height = (space.height - gap * CGFloat(rows - 1)) / CGFloat(rows)
        for (index, tile) in subviews.enumerated() {
            let (row, column) = index.quotientAndRemainder(dividingBy: columns)
            let inRow = min(columns, subviews.count - row * columns)
            let width = (space.width - gap * CGFloat(inRow - 1)) / CGFloat(inRow)
            tile.place(
                at: CGPoint(x: space.minX + CGFloat(column) * (width + gap), y: space.minY + CGFloat(row) * (height + gap)),
                proposal: ProposedViewSize(width: width, height: height)
            )
        }
    }

    private func columns(for tiles: Int, in space: CGSize) -> Int {
        func off(_ columns: Int) -> CGFloat {
            let rows = (CGFloat(tiles) / CGFloat(columns)).rounded(.up)
            return abs(log((space.width / CGFloat(columns)) / (space.height / rows) / 0.85))
        }
        return (1 ... tiles).min { off($0) < off($1) } ?? 1
    }
}

private struct TileView: View {
    let tile: Tile
    let isSmall: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: isSmall ? 18 : 26, style: .continuous)
        ZStack {
            Palette.surface
            Avatar(title: tile.name, size: isSmall ? 56 : 88, stamp: true)
            if let picture = tile.picture { CallVideo(picture: picture, isMirrored: tile.isMirrored) }
        }
        .overlay(alignment: .bottomLeading) {
            HStack(spacing: 5) {
                if tile.isMuted { Image(systemName: "mic.slash.fill").font(.system(size: 11, weight: .semibold)) }
                Text(who).font(.system(size: 13, weight: .medium)).lineLimit(1)
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(.black.opacity(0.55), in: Capsule())
            .padding(8)
        }
        .clipShape(shape)
        .overlay { shape.strokeBorder(Palette.green, lineWidth: 3).opacity(tile.isSpeaking ? 1 : 0) }
        .animation(.easeOut(duration: 0.15), value: tile.isSpeaking)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([who, tile.isMuted ? "muted" : nil, tile.picture == nil ? nil : "camera on", tile.isSpeaking ? "talking" : nil]
            .compactMap { $0 }.joined(separator: ", "))
    }

    private var who: String { tile.isMe ? "You" : tile.name }
}

// MARK: - What they share

/// What there is to say or ask about the call.
private struct Notices: View {
    let ongoing: OngoingCall

    private var text: String? {
        if let notice = ongoing.notice { return notice }
        if ongoing.trouble { return "Some of what they send can't be decrypted, so it isn't played." }
        let blocked = ongoing.blocked
        guard !blocked.isEmpty else { return nil }
        return "You've blocked \(blocked.joined(separator: " and ")), who's in this call too. You won't hear or see them, but they can hear and see you."
    }

    var body: some View {
        if let text {
            Text(text)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Color(rgb: 0x5A3E00))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(Color(rgb: 0xFFE3A3), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                .frame(maxWidth: 420)
                .onChange(of: text, initial: true) { _, text in AccessibilityNotification.Announcement(text).post() }
        } else if ongoing.asksForCamera {
            AskForCamera(name: ongoing.name)
        }
    }
}

/// They turned a voice call into a video call; it takes two.
private struct AskForCamera: View {
    @Environment(AppModel.self) private var model
    let name: String

    var body: some View {
        let question = "\(name) turned on their camera. Turn yours on too?"
        VStack(spacing: 10) {
            Text(question)
                .font(.system(size: 15))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
            HStack(spacing: 10) {
                pill("Not now", ground: Palette.surface, tint: Palette.text) { model.calls.keepCameraOff() }
                pill("Turn on", ground: Palette.marigold, tint: Palette.ink) { Task { await model.calls.turnCameraOn() } }
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .background(Palette.home, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(Palette.line, lineWidth: 1))
        .frame(maxWidth: 420)
        .onAppear { AccessibilityNotification.Announcement(question).post() }
    }

    private func pill(_ label: String, ground: Color, tint: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(tint)
                .padding(.horizontal, 20)
                .frame(minHeight: 44)
                .background(ground, in: Capsule())
                .contentShape(Capsule())
        }
        .buttonStyle(PressScale())
    }
}

/// The code to read out to each other. It changes with the call's keys.
private struct CallCheck: View {
    @Environment(AppModel.self) private var model
    let keyIndex: UInt32?
    /// There to be read, rather than to be unfolded first.
    var staysOpen = false
    @State private var isUnfolded = false
    @State private var code: String?

    private var isOpen: Bool { staysOpen || isUnfolded }

    var body: some View {
        Button { isUnfolded.toggle() } label: {
            VStack(spacing: 6) {
                Label("End-to-end encrypted", systemImage: "lock.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(Palette.secondary)
                if isOpen {
                    Text(code ?? "…")
                        .font(.display(26))
                        .foregroundStyle(Palette.text)
                    Text("Read it out: if everyone sees this code, nobody's in the middle. It changes as the call goes on.")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.secondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 250)
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .overlay(RoundedRectangle(cornerRadius: 20, style: .continuous).strokeBorder(Palette.line, lineWidth: 1))
        }
        .buttonStyle(.plain)
        .allowsHitTesting(!staysOpen)
        .task(id: "\(isOpen) \(keyIndex ?? 0)") {
            if isOpen { code = await model.calls.check() }
        }
    }
}

/// The buttons of a call you're in. The camera's turns a voice call into a
/// video call, and back.
private struct Controls: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall

    var body: some View {
        let calls = model.calls
        Buttons {
            if ongoing.camera, ongoing.canFlip {
                CallButton(label: "Flip", symbol: "arrow.triangle.2.circlepath.camera.fill", ground: Palette.surface, tint: Palette.text) { calls.flipCamera() }
            }
            CallButton(label: "Camera", symbol: "video.fill", on: ongoing.camera) {
                if ongoing.camera { calls.turnCameraOff() } else { Task { await calls.turnCameraOn() } }
            }
            CallButton(label: "Mute", symbol: "mic.slash.fill", on: ongoing.muted) { calls.setMuted(!ongoing.muted) }
            #if os(iOS)
            CallButton(label: "Speaker", symbol: "speaker.wave.2.fill", on: ongoing.speaker) { calls.setSpeaker(!ongoing.speaker) }
            #endif
            CallButton(label: ongoing.call.isGroup ? "Leave" : "Hang up", symbol: "phone.down.fill", ground: hangUpRed, tint: .white) { Task { await calls.end() } }
        }
    }
}

private struct Buttons<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(alignment: .top, spacing: 0) { content }
            .frame(maxWidth: 520)
            .padding(.horizontal, 14)
            .padding(.top, 12)
            .padding(.bottom, 16)
            .frame(maxWidth: .infinity, minHeight: 116)
    }
}

private struct CallButton: View {
    let label: String
    let symbol: String
    let ground: Color
    let tint: Color
    let size: CGFloat
    var isOn = false
    let action: () -> Void

    init(label: String, symbol: String, ground: Color, tint: Color, size: CGFloat = 60, action: @escaping () -> Void) {
        (self.label, self.symbol, self.ground, self.tint, self.size, self.action) = (label, symbol, ground, tint, size, action)
    }

    /// A switch: filled while it's on.
    init(label: String, symbol: String, on: Bool, action: @escaping () -> Void) {
        self.init(label: label, symbol: symbol, ground: on ? Palette.text : Palette.surface, tint: on ? Palette.home : Palette.text, action: action)
        isOn = on
    }

    var body: some View {
        VStack(spacing: 7) {
            Button(action: action) {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.36, weight: .semibold))
                    .foregroundStyle(tint)
                    .frame(width: size, height: size)
                    .background(ground, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(label)
            .accessibilityAddTraits(isOn ? .isSelected : [])
            Text(label)
                .font(.system(size: 12.5))
                .foregroundStyle(Palette.text.opacity(0.75))
                .lineLimit(1)
                .fixedSize()
                .accessibilityHidden(true)
        }
        .frame(maxWidth: .infinity)
    }
}

private let hangUpRed = Color(rgb: 0xE5484D)

// MARK: - Put away

#if os(iOS)
private struct PutAwayButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        RoundButton(systemImage: "chevron.down", label: "Back to your chats") { model.calls.setMinimized(true) }
    }
}
#endif

/// The call, put away: tap to come back to it, drag it out of the way.
private struct CallCard: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall
    let scene: CallScene
    let moved: (CGRect) -> Void

    var body: some View {
        let theirs = ongoing.people.lazy.compactMap { scene.others[$0.identity] }.first(where: \.isReadable)
        let margins = EdgeInsets(top: 6, leading: 12, bottom: 96, trailing: 12)
        let label = "Back to the call with \(ongoing.name)"
        let open = { model.calls.setMinimized(false) }
        if let picture = theirs ?? scene.own {
            Floating(width: 112, height: 164, radius: 22, label: label, margins: margins, moved: moved, action: open) {
                CallVideo(picture: picture, isMirrored: theirs == nil && scene.isMirrored)
                    .overlay(alignment: .bottom) {
                        ongoing.status
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 3)
                            .background(.black.opacity(0.55), in: Capsule())
                            .padding(8)
                    }
            }
        } else {
            Floating(width: 188, height: 52, radius: 26, label: label, margins: margins, moved: moved, action: open) {
                HStack(spacing: 9) {
                    Image(systemName: "phone.fill")
                    Text(ongoing.name).frame(maxWidth: .infinity, alignment: .leading)
                    ongoing.status.fontWeight(.medium)
                }
                .font(.system(size: 15, weight: .semibold))
                .lineLimit(1)
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 16)
                .frame(maxHeight: .infinity)
                .background(Palette.green)
            }
        }
    }
}

/// Floats over what's behind it, from corner to corner as it's dragged. It
/// starts at the top right.
private struct Floating<Content: View>: View {
    let width: CGFloat
    let height: CGFloat
    let radius: CGFloat
    let label: String
    let margins: EdgeInsets
    var moved: (CGRect) -> Void = { _ in }
    let action: () -> Void
    @ViewBuilder let content: Content

    /// As shares of the room there is, so it keeps its corner when that changes.
    @State private var place = UnitPoint.topTrailing
    /// Where it was when the finger came down.
    @State private var origin: UnitPoint?

    var body: some View {
        GeometryReader { space in
            let room = CGSize(
                width: max(space.size.width - margins.leading - margins.trailing - width, 1),
                height: max(space.size.height - margins.top - margins.bottom - height, 1)
            )
            let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
            content
                .frame(width: width, height: height)
                .background(.black)
                .clipShape(shape)
                .contentShape(shape)
                .shadow(color: .black.opacity(0.35), radius: 10, y: 4)
                .onTapGesture(perform: action)
                .gesture(drag(in: room))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(label)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction(.default, action)
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { moved($0) }
                .offset(x: margins.leading + place.x * room.width, y: margins.top + place.y * room.height)
        }
        .animation(.easeOut(duration: 0.2), value: margins)
    }

    private func drag(in room: CGSize) -> some Gesture {
        func moved(by distance: CGSize, from start: UnitPoint) -> UnitPoint {
            UnitPoint(x: min(max(start.x + distance.width / room.width, 0), 1), y: min(max(start.y + distance.height / room.height, 0), 1))
        }
        return DragGesture(coordinateSpace: .global)
            .onChanged { drag in
                let start = origin ?? place
                origin = start
                place = moved(by: drag.translation, from: start)
            }
            .onEnded { drag in
                // On to the corner it was thrown at.
                let end = moved(by: drag.predictedEndTranslation, from: origin ?? place)
                origin = nil
                withAnimation(.spring(duration: 0.35)) { place = UnitPoint(x: end.x.rounded(), y: end.y.rounded()) }
            }
    }
}

// MARK: - In the chat

/// Under a chat's header: a call going on there without this device.
struct CallGoingOn: View {
    let call: CallView
    let join: () -> Void

    var body: some View {
        let isOpen = call.state == .open
        Button(action: join) {
            HStack(spacing: 10) {
                Image(systemName: call.video ? "video.fill" : "phone.fill")
                Text(isOpen ? "\(call.video ? "Video call" : "Call") going on" : "You're on this call on another device")
                    .frame(maxWidth: .infinity, alignment: .leading)
                if isOpen {
                    Text("Join")
                        .foregroundStyle(.white)
                        .padding(.horizontal, 18)
                        .frame(minHeight: 38)
                        .background(Palette.ink, in: Capsule())
                }
            }
            .font(.system(size: 15, weight: .semibold))
            .foregroundStyle(Palette.ink)
            .padding(.leading, 18)
            .padding(.trailing, 6)
            .padding(.vertical, 5)
            .frame(minHeight: 48)
            .background(Palette.green, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .allowsHitTesting(isOpen)
        .padding(.horizontal, 14)
        .padding(.bottom, 4)
    }
}
