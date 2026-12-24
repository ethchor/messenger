#if os(iOS)
import AVKit
import LiveKit
import SwiftUI

/// The call in the system's own small window over other apps
/// (picture-in-picture). It comes by itself when someone leaves the app
/// during a call, and lets our camera go on meanwhile.
@MainActor
final class FloatingCall: NSObject, AVPictureInPictureControllerDelegate {
    private let calls: Calls
    private let content = AVPictureInPictureVideoCallViewController()
    private let controller: AVPictureInPictureController
    private var comingBack: NSObjectProtocol?

    /// Over `page`, which shows the call in the app; nil where the system has
    /// no such windows.
    init?(over page: UIView, model: AppModel, appearance: Appearance) {
        guard AVPictureInPictureController.isPictureInPictureSupported() else { return nil }
        calls = model.calls
        controller = AVPictureInPictureController(contentSource: .init(activeVideoCallSourceView: page, contentViewController: content))
        super.init()
        let view = UIHostingController(rootView: FloatingCallView { [weak content] in content?.preferredContentSize = $0 }
            .environment(model)
            .environment(appearance)
            .environment(\.colorScheme, .dark))
        content.overrideUserInterfaceStyle = .dark
        content.preferredContentSize = FloatingCallView.withoutPicture
        content.addChild(view)
        view.view.frame = content.view.bounds
        view.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        content.view.addSubview(view.view)
        view.didMove(toParent: content)
        controller.delegate = self
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        // The system leaves it up when someone comes back by the app's icon.
        comingBack = NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                if let self, self.controller.isPictureInPictureActive { self.controller.stopPictureInPicture() }
            }
        }
    }

    /// The call is over.
    func close() {
        if let comingBack { NotificationCenter.default.removeObserver(comingBack) }
        controller.canStartPictureInPictureAutomaticallyFromInline = false
        controller.stopPictureInPicture()
        controller.contentSource = nil
        calls.setFloating(false)
    }

    // MARK: - What the system says, on the main thread

    nonisolated func pictureInPictureControllerWillStartPictureInPicture(_: AVPictureInPictureController) {
        MainActor.assumeIsolated { calls.setFloating(true) }
    }

    nonisolated func pictureInPictureController(_: AVPictureInPictureController, failedToStartPictureInPictureWithError error: Error) {
        MainActor.assumeIsolated {
            Calls.log.warning("the call can't float over other apps: \(error.localizedDescription)")
            calls.setFloating(false)
        }
    }

    nonisolated func pictureInPictureControllerDidStopPictureInPicture(_: AVPictureInPictureController) {
        MainActor.assumeIsolated { calls.setFloating(false) }
    }

    /// Someone tapped it to come back: to the call, even if it was put away.
    nonisolated func pictureInPictureController(
        _: AVPictureInPictureController,
        restoreUserInterfaceForPictureInPictureStopWithCompletionHandler done: @escaping (Bool) -> Void
    ) {
        MainActor.assumeIsolated { calls.setMinimized(false) }
        done(true)
    }
}

/// What the window shows: their picture, or else ours, or who it's with. In a
/// group, whoever talks, or did last.
private struct FloatingCallView: View {
    @Environment(AppModel.self) private var model
    /// Told what shape the window should have.
    let shaped: (CGSize) -> Void
    @State private var talker: String?

    static let withoutPicture = CGSize(width: 10, height: 10)
    private static let upright = CGSize(width: 9, height: 16)

    var body: some View {
        let calls = model.calls
        ZStack {
            HomeGround()
            if let ongoing = calls.ongoing {
                let isGroup = ongoing.call.isGroup
                // Nothing is drawn, or fetched, for a window that isn't there.
                let scene = calls.isFloating ? calls.scene : CallScene()
                let person = shown(ongoing.people, scene)
                let theirs = person.flatMap { scene.others[$0.identity] }.flatMap { $0.isReadable ? $0 : nil }
                let picture = theirs ?? (isGroup && person != nil ? nil : scene.own)
                if let picture {
                    CallVideo(picture: picture, isMirrored: theirs == nil && scene.isMirrored, isFloating: true)
                        .background { PictureShape(track: picture.track, changed: shaped).id(ObjectIdentifier(picture.track)) }
                        .overlay(alignment: .bottom) {
                            if theirs == nil { label(ongoing.status) } else if isGroup, let person { label(Text(person.username)) }
                        }
                } else {
                    Someone(name: isGroup ? person?.username ?? ongoing.name : ongoing.name, isGroup: isGroup && person == nil, status: ongoing.status)
                        .onAppear { shaped(Self.withoutPicture) }
                }
            }
        }
        .onChange(of: calls.scene.speaking) { _, speaking in
            if let now = calls.ongoing?.people.first(where: { speaking.contains($0.identity) && !$0.muted }) { talker = now.identity }
        }
    }

    private func shown(_ people: [CallPerson], _ scene: CallScene) -> CallPerson? {
        people.first { $0.identity == talker } ?? people.first { scene.others[$0.identity]?.isReadable == true } ?? people.first
    }

    private func label(_ text: Text) -> some View {
        text
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(.white)
            .lineLimit(1)
            .padding(.horizontal, 9)
            .padding(.vertical, 3)
            .background(.black.opacity(0.55), in: Capsule())
            .padding(8)
    }

    /// As their picture turns, so does the window.
    private struct PictureShape: View {
        @StateObject private var info: TrackDelegateObserver
        let changed: (CGSize) -> Void

        init(track: any Track & VideoTrack, changed: @escaping (CGSize) -> Void) {
            _info = StateObject(wrappedValue: TrackDelegateObserver(track: track))
            self.changed = changed
        }

        var body: some View {
            Color.clear.onChange(of: shape, initial: true) { _, shape in changed(shape) }
        }

        private var shape: CGSize {
            guard let size = info.dimensions, size.width > 0, size.height > 0 else { return FloatingCallView.upright }
            // Past these, it would be a sliver.
            let wide = min(max(CGFloat(size.width) / CGFloat(size.height), 9 / 16), 16 / 9)
            return CGSize(width: 16 * wide, height: 16)
        }
    }

    /// No picture: their face and name, and how long it's been.
    private struct Someone: View {
        let name: String
        let isGroup: Bool
        let status: Text

        var body: some View {
            GeometryReader { space in
                let side = min(space.size.width, space.size.height)
                VStack(spacing: side * 0.03) {
                    Avatar(title: name, isGroup: isGroup, size: side * 0.46, stamp: true)
                        .padding(.bottom, side * 0.03)
                    Text(name)
                        .font(.system(size: side * 0.1, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    status
                        .font(.system(size: side * 0.085))
                        .foregroundStyle(Palette.secondary)
                }
                .lineLimit(1)
                .padding(.horizontal, side * 0.06)
                .frame(width: space.size.width, height: space.size.height)
            }
        }
    }
}
#endif
