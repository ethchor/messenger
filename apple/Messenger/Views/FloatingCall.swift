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
    private var watching: [NSObjectProtocol] = []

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
        content.addChild(view)
        view.view.frame = content.view.bounds
        view.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        content.view.addSubview(view.view)
        view.didMove(toParent: content)
        controller.delegate = self
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        shape()
        // It comes up in the shape it has by then.
        watch(UIApplication.willResignActiveNotification) { $0.shape() }
        // The system leaves it up when someone comes back by the app's icon.
        watch(UIApplication.didBecomeActiveNotification) {
            if $0.controller.isPictureInPictureActive { $0.controller.stopPictureInPicture() }
        }
    }

    private func watch(_ name: Notification.Name, _ act: @escaping @MainActor (FloatingCall) -> Void) {
        watching.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { if let self { act(self) } }
        })
    }

    private func shape() {
        guard let ongoing = calls.ongoing else { return }
        let picture = Shown(ongoing, calls.scene).picture
        content.preferredContentSize = Shown.shape(picture != nil, picture?.track.dimensions)
    }

    /// The call is over.
    func close() {
        watching.forEach(NotificationCenter.default.removeObserver)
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

/// What the window shows of a call: their picture, or else ours, or who it's
/// with. In a group, whoever talks.
private struct Shown {
    /// In a group; between two, there's no doubt about who.
    let person: CallPerson?
    let picture: CallPicture?
    let isOurs: Bool

    init(_ ongoing: OngoingCall, _ scene: CallScene) {
        func theirs(_ person: CallPerson) -> CallPicture? {
            scene.others[person.identity].flatMap { $0.isReadable ? $0 : nil }
        }
        let people = ongoing.people
        if ongoing.call.isGroup, let person = people.first(where: { $0.identity == scene.talker }) ?? people.first(where: { theirs($0) != nil }) ?? people.first {
            self.person = person
            picture = theirs(person)
            isOurs = false
        } else {
            person = nil
            let other = people.lazy.compactMap(theirs).first
            picture = other ?? scene.own
            isOurs = other == nil
        }
    }

    /// The window's: that of the picture, once it's known.
    static func shape(_ hasPicture: Bool, _ size: Dimensions?) -> CGSize {
        guard hasPicture else { return CGSize(width: 10, height: 10) }
        guard let size, size.width > 0, size.height > 0 else { return CGSize(width: 9, height: 16) }
        // Past these, it would be a sliver.
        let wide = min(max(CGFloat(size.width) / CGFloat(size.height), 9 / 16), 16 / 9)
        return CGSize(width: 16 * wide, height: 16)
    }
}

private struct FloatingCallView: View {
    @Environment(AppModel.self) private var model
    /// Told what shape the window should have.
    let shaped: (CGSize) -> Void

    var body: some View {
        let calls = model.calls
        ZStack {
            HomeGround()
            if let ongoing = calls.ongoing {
                // Nothing is drawn, or fetched, for a window that isn't there.
                let scene = calls.isFloating ? calls.scene : CallScene()
                let shown = Shown(ongoing, scene)
                let name = shown.person?.username
                if let picture = shown.picture {
                    CallVideo(picture: picture, isMirrored: shown.isOurs && scene.isMirrored, isFloating: true)
                        .background { PictureShape(track: picture.track, changed: shaped).id(ObjectIdentifier(picture.track)) }
                        .overlay(alignment: .bottom) {
                            if shown.isOurs { label(ongoing.status) } else if let name { label(Text(name)) }
                        }
                } else {
                    Someone(ongoing: ongoing, person: name)
                        .onAppear { if calls.isFloating { shaped(Shown.shape(false, nil)) } }
                }
            }
        }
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
            let shape = Shown.shape(true, info.dimensions)
            // A new picture says a size or two before its own.
            Color.clear.task(id: shape) {
                try? await Task.sleep(for: .milliseconds(200))
                if !Task.isCancelled { changed(shape) }
            }
        }
    }

    /// No picture: their face and name, and how long it's been.
    private struct Someone: View {
        let ongoing: OngoingCall
        /// In a group, one of them.
        let person: String?

        var body: some View {
            GeometryReader { space in
                let side = min(space.size.width, space.size.height)
                VStack(spacing: side * 0.03) {
                    Group {
                        if let person { Avatar(title: person, size: side * 0.46, stamp: true) } else { CallAvatar(ongoing: ongoing, size: side * 0.46) }
                    }
                    .padding(.bottom, side * 0.03)
                    Text(person ?? ongoing.name)
                        .font(.system(size: side * 0.1, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    ongoing.status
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
