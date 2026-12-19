import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// Where a call shows: on the iPhone, a window above the app's own, so it's
/// over open sheets and the app lock too (it gives away no chats); on the
/// Mac, a small window of its own, there even with the main one closed.
@MainActor
final class CallWindow {
    private let model: AppModel
    private let appearance: Appearance

    init(model: AppModel, appearance: Appearance) {
        self.model = model
        self.appearance = appearance
        model.calls.onChange = { [weak self] call in self?.show(call != nil) }
        show(model.calls.ongoing != nil)
    }

    private var content: some View {
        CallScreen()
            .environment(model)
            .environment(appearance)
            .environment(\.colorScheme, .dark)
    }

    #if os(iOS)
    private var window: UIWindow?

    private func show(_ on: Bool) {
        guard on else {
            window?.isHidden = true
            window = nil
            return
        }
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard window == nil, let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else { return }
        scene.windows.forEach { $0.endEditing(true) }
        let window = CallUIWindow(windowScene: scene)
        window.windowLevel = .normal + 1
        window.overrideUserInterfaceStyle = .dark
        let controller = UIHostingController(rootView: content)
        controller.view.backgroundColor = .clear
        window.rootViewController = controller
        window.isPutAway = { [weak model] in model?.calls.ongoing?.minimized ?? true }
        window.isHidden = false
        self.window = window
    }
    #else
    private var panel: NSPanel?

    private func show(_ on: Bool) {
        guard on else {
            panel?.close()
            panel = nil
            return
        }
        guard panel == nil else { return }
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 340, height: 520),
            styleMask: [.titled, .fullSizeContentView, .nonactivatingPanel],
            backing: .buffered, defer: false
        )
        panel.title = "Call"
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isMovableByWindowBackground = true
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.appearance = NSAppearance(named: .darkAqua)
        panel.contentView = NSHostingView(rootView: content)
        panel.center()
        panel.orderFrontRegardless()
        self.panel = panel
    }
    #endif
}

#if os(iOS)
/// Lets touches through to the app while the call is put away.
private final class CallUIWindow: UIWindow {
    var isPutAway: () -> Bool = { false }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        isPutAway() ? nil : super.hitTest(point, with: event)
    }
}
#endif

private let hangUpRed = Color(rgb: 0xE5484D)

struct CallScreen: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        ZStack {
            if let ongoing = model.calls.ongoing, !ongoing.minimized {
                CallDetails(ongoing: ongoing)
                    .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: model.calls.ongoing?.minimized)
    }
}

private struct CallDetails: View {
    @Environment(AppModel.self) private var model
    let ongoing: OngoingCall

    private var ringing: Bool { ongoing.call.state == .ringing }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                #if os(iOS)
                if ongoing.isHere, !ringing {
                    RoundButton(systemImage: "chevron.down", label: "Back to your chats") { model.calls.setMinimized(true) }
                }
                #endif
                Spacer()
            }
            .frame(height: 46)
            .padding(16)
            GeometryReader { space in
                ScrollView {
                    who.frame(maxWidth: .infinity, minHeight: space.size.height)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
            controls
                .frame(maxWidth: .infinity, minHeight: 132)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)
        }
        .background { HomeGround().ignoresSafeArea() }
    }

    private var who: some View {
        VStack(spacing: 8) {
            Avatar(title: ongoing.name, size: 132, stamp: true)
                .padding(.bottom, 14)
                .accessibilityHidden(true)
            Text(ongoing.name)
                .font(.display(34))
                .displayTracking(34)
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
                .lineLimit(2)
                .accessibilityAddTraits(.isHeader)
            CallStatus(ongoing: ongoing)
                .font(.system(size: 17))
                .foregroundStyle(Palette.secondary)
            if let warning = ongoing.problem ?? (ongoing.trouble ? "Some sound can't be decrypted, so it isn't played" : nil) {
                Text(warning)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color(rgb: 0x5A3E00))
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .background(Color(rgb: 0xFFE3A3), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                    .padding(.top, 8)
            }
            if ongoing.call.state == .active {
                CallCheckButton(keyIndex: ongoing.call.media?.keyIndex)
                    .padding(.top, 12)
            }
        }
        .padding(.horizontal, 24)
    }

    @ViewBuilder
    private var controls: some View {
        let calls = model.calls
        if ongoing.isHere {
            HStack(alignment: .top) {
                Spacer()
                if ringing {
                    CallButton(label: "Decline", symbol: "phone.down.fill", ground: hangUpRed, tint: .white) { Task { await calls.end() } }
                    Spacer()
                    CallButton(label: "Answer", symbol: "phone.fill", ground: Palette.green, tint: Palette.ink) {
                        Task { await calls.answer(ongoing.call.id) }
                    }
                } else {
                    CallButton(label: "Mute", symbol: "mic.slash.fill", on: ongoing.muted) { calls.setMuted(!ongoing.muted) }
                    Spacer()
                    CallButton(label: "Hang up", symbol: "phone.down.fill", ground: hangUpRed, tint: .white) { Task { await calls.end() } }
                    #if os(iOS)
                    Spacer()
                    CallButton(label: "Speaker", symbol: "speaker.wave.2.fill", on: ongoing.speaker) { calls.setSpeaker(!ongoing.speaker) }
                    #endif
                }
                Spacer()
            }
        }
    }
}

/// What's happening: a timer once you're talking.
private struct CallStatus: View {
    let ongoing: OngoingCall

    var body: some View {
        if ongoing.call.state == .active, ongoing.connected {
            CallLength(since: ongoing.call.answeredAtMs)
        } else {
            Text(text).accessibilityAddTraits(.updatesFrequently)
        }
    }

    private var text: String {
        switch ongoing.call.state {
        case .calling: return "Calling…"
        case .ringing: return "is calling you"
        case .active: return "Connecting…"
        case .elsewhere: return "Answered on another device"
        default: break
        }
        switch ongoing.call.endReason {
        case .declined: return "Declined"
        case .busy: return "On another call"
        case .noAnswer: return "No answer"
        case .missed: return "Missed"
        default: return "Call ended"
        }
    }
}

/// "0:42", ticking.
private struct CallLength: View {
    let since: Int64?

    var body: some View {
        let start = since.map { Date(timeIntervalSince1970: Double($0) / 1000) } ?? .now
        Text(timerInterval: start ... start.addingTimeInterval(24 * 3600), countsDown: false)
            .monospacedDigit()
    }
}

/// The code to read out to each other. It changes with the call's keys.
private struct CallCheckButton: View {
    @Environment(AppModel.self) private var model
    let keyIndex: UInt32?
    @State private var open = false
    @State private var code: String?

    var body: some View {
        Button { open.toggle() } label: {
            VStack(spacing: 6) {
                Label("End-to-end encrypted", systemImage: "lock.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(Palette.secondary)
                if open {
                    Text(code ?? "…")
                        .font(.display(26))
                        .foregroundStyle(Palette.text)
                    Text("Read it out: if you both see this code, nobody's in the middle. It changes as the call goes on.")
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
        .task(id: "\(open) \(keyIndex ?? 0)") {
            if open { code = await model.calls.check() }
        }
    }
}

private struct CallButton: View {
    let label: String
    let symbol: String
    let ground: Color
    let tint: Color
    var selected = false
    let action: () -> Void

    init(label: String, symbol: String, ground: Color, tint: Color, action: @escaping () -> Void) {
        (self.label, self.symbol, self.ground, self.tint, self.action) = (label, symbol, ground, tint, action)
    }

    /// A switch: filled while it's on.
    init(label: String, symbol: String, on: Bool, action: @escaping () -> Void) {
        self.init(label: label, symbol: symbol, ground: on ? Palette.text : Palette.surface, tint: on ? Palette.home : Palette.text, action: action)
        selected = on
    }

    var body: some View {
        VStack(spacing: 8) {
            Button(action: action) {
                Image(systemName: symbol)
                    .font(.system(size: 26, weight: .semibold))
                    .foregroundStyle(tint)
                    .frame(width: 72, height: 72)
                    .background(ground, in: Circle())
                    .contentShape(Circle())
            }
            .buttonStyle(PressScale())
            .accessibilityLabel(label)
            .accessibilityAddTraits(selected ? .isSelected : [])
            Text(label)
                .font(.system(size: 13))
                .foregroundStyle(Palette.secondary)
                .accessibilityHidden(true)
        }
    }
}

/// The call, put away: tap to come back to it.
struct CallBar: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let ongoing = model.calls.ongoing, ongoing.minimized {
            Button { model.calls.setMinimized(false) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "phone.fill")
                    Text(ongoing.name).lineLimit(1)
                    Spacer()
                    if ongoing.call.state == .active { CallLength(since: ongoing.call.answeredAtMs) } else { Text("Calling…") }
                }
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 18)
                .frame(minHeight: 44)
                .background(Palette.green.ignoresSafeArea(edges: .top))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Opens the call")
            .transition(.move(edge: .top).combined(with: .opacity))
        }
    }
}
