import LiveKit
import SwiftUI

/// A camera's picture, filling its place. There's nothing to see of it until
/// it's sure to have come encrypted, and the first one is here.
struct CallVideo: View {
    let picture: CallPicture
    var isMirrored = false
    /// Filling cuts off what doesn't fit, which leaves little of a wide
    /// picture on a tall screen. With this, most of it stays, between bars.
    var keepsMost = false
    /// It has to go on with the app in the background, where the usual way of
    /// drawing isn't allowed.
    var isFloating = false

    var body: some View {
        // In place even while it's hidden: LiveKit only sends what has one.
        MovingPicture(track: picture.track, isMirrored: isMirrored, keepsMost: keepsMost, isFloating: isFloating)
            .opacity(picture.isReadable ? 1 : 0)
            .id(ObjectIdentifier(picture.track))
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

private struct MovingPicture: View {
    let track: any Track & VideoTrack
    let isMirrored: Bool
    let keepsMost: Bool
    let isFloating: Bool
    @StateObject private var info: TrackDelegateObserver
    @State private var hasBegun = false

    init(track: any Track & VideoTrack, isMirrored: Bool, keepsMost: Bool, isFloating: Bool) {
        (self.track, self.isMirrored, self.keepsMost, self.isFloating) = (track, isMirrored, keepsMost, isFloating)
        _info = StateObject(wrappedValue: TrackDelegateObserver(track: track))
    }

    var body: some View {
        GeometryReader { space in
            let size = size(in: space.size)
            SwiftUIVideoView(
                track, layoutMode: .fill, mirrorMode: isMirrored ? .mirror : .off, renderMode: isFloating ? .sampleBuffer : .auto,
                isRendering: Binding(get: { hasBegun }, set: { if $0 { hasBegun = true } })
            )
            .frame(width: size.width, height: size.height)
            .frame(width: space.size.width, height: space.size.height)
        }
        .background(.black)
        .opacity(hasBegun ? 1 : 0)
        .animation(.easeOut(duration: 0.2), value: hasBegun)
    }

    /// The whole place, as long as that shows at least 9/16 of the picture.
    private func size(in place: CGSize) -> CGSize {
        guard keepsMost, let picture = info.dimensions, picture.width > 0, picture.height > 0, place.width > 0, place.height > 0 else { return place }
        let shape = CGFloat(picture.width) / CGFloat(picture.height)
        let wanted = place.width / place.height
        let shown = min(max(wanted, shape * 9 / 16), shape * 16 / 9)
        return shown > wanted ? CGSize(width: place.width, height: place.width / shown) : CGSize(width: place.height * shown, height: place.height)
    }
}
