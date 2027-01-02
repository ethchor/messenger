import SwiftUI

// Opening a chat or a thread at one of its messages: one that was found, or
// that we're reminded of. The Android app has the same (Finding.kt).

/// The message that was just come to, and where the chat stays as more of it
/// is read. An object that stays the same: only the messages it's about are
/// drawn again.
@MainActor
@Observable
final class Found {
    /// The message that lights up.
    var id: String?
    /// The message at the top, which stays there when there's more above it.
    @ObservationIgnored var kept: String?
    /// The messages in sight, and when one last came into it.
    @ObservationIgnored private(set) var inSight: Set<String> = []
    @ObservationIgnored private var moved = Date.distantPast
    /// More from further up is on its way.
    @ObservationIgnored var looksUp = false
    /// There's more than a screen of messages under what's in sight.
    var isFar = false

    func appeared(_ id: String) {
        inSight.insert(id)
        moved = .now
    }

    func disappeared(_ id: String) {
        inSight.remove(id)
    }

    /// Waits for the list to come to rest: while it still rolls, it can't be
    /// kept where it is.
    func atRest() async {
        while moved.timeIntervalSinceNow > -0.15 {
            guard (try? await Task.sleep(for: .milliseconds(50))) != nil else { return }
        }
    }
}

extension View {
    /// Goes on the messages of a chat or a thread: says whether its end is far.
    func saysHowFar(_ found: Found) -> some View {
        onGeometryChange(for: Bool?.self) { list in
            guard let seen = list.bounds(of: .scrollView(axis: .vertical)) else { return nil }
            let under = list.size.height - seen.maxY
            // In between it stays what it was, or the way back would flicker.
            return under > seen.height ? true : under < seen.height / 2 ? false : nil
        } action: { far in
            if let far, far != found.isFar { found.isFar = far }
        }
    }
}

/// Brings the message that's looked for into view, once it's there, and lights
/// it up. Far up in a chat or a thread, a button leads back to its end.
struct LooksBack: ViewModifier {
    @Environment(AppModel.self) private var model
    let found: Found
    let messages: [MessageView]
    /// The row at the end, which isn't always a message's.
    var last: String?
    let isThread: Bool
    let proxy: ScrollViewProxy

    /// What's looked for here, once it's among the messages.
    private var wanted: Focus? {
        guard let focus = model.focus, (model.openThread != nil) == isThread,
              messages.contains(where: { $0.id == focus.messageId })
        else { return nil }
        return focus
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: wanted, initial: true) { _, focus in
                guard let focus else { return }
                proxy.scrollTo(focus.messageId, anchor: .center)
                // Again when what's around it has its real height. And a chat
                // that's only just opening goes nowhere before its page has
                // slid in, which takes half a second.
                let times = found.inSight.isEmpty ? 14 : 4
                Task {
                    for _ in 0..<times where model.focus == focus {
                        try? await Task.sleep(for: .milliseconds(50))
                        proxy.scrollTo(focus.messageId, anchor: .center)
                    }
                    found.id = focus.messageId
                    model.focused(focus)
                }
            }
            .onChange(of: messages.first?.id) {
                guard let kept = found.kept else { return }
                found.kept = nil
                proxy.scrollTo(kept, anchor: .top)
                Task {
                    // Again once those above it are there.
                    try? await Task.sleep(for: .milliseconds(30))
                    proxy.scrollTo(kept, anchor: .top)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                let isPart = !isThread && model.around != nil
                ZStack {
                    if isPart || found.isFar {
                        RoundButton(systemImage: "chevron.down", label: "Back to the latest messages") { back(from: isPart) }
                            .transition(.scale(scale: 0.7).combined(with: .opacity))
                    }
                }
                .animation(.easeOut(duration: 0.2), value: isPart || found.isFar)
                .padding(.trailing, 14)
                .padding(.bottom, 12)
            }
    }

    /// From a part of the chat further up, the latest have to be read first.
    private func back(from part: Bool) {
        guard part else {
            if let last { withAnimation(.easeOut(duration: 0.3)) { proxy.scrollTo(last, anchor: .bottom) } }
            return
        }
        Task {
            await model.showLatest()
            if let last { proxy.scrollTo(last, anchor: .bottom) }
        }
    }
}

/// What the ring around a message goes by: the bubble, a picture on its own,
/// or the cards of an album.
struct MessageOutline {
    var corners: RectangleCornerRadii
    /// What's free around it in its place.
    var free = EdgeInsets()
}

extension EnvironmentValues {
    /// This message was just come to, and is in parts: each has a ring of its own.
    @Entry fileprivate var ringsParts = false
}

/// A part of a message that has no one outline.
struct RingedPart: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.ringsParts) private var ringed
    let outline: MessageOutline

    func body(content: Content) -> some View {
        content.overlay {
            if ringed {
                LitUp.Ring(outline: outline, closesIn: !reduceMotion)
                    .transition(.asymmetric(insertion: .identity, removal: .opacity))
            }
        }
    }
}

/// A message that was just come to: a ring closes in around it, and it gives a
/// nudge. The ring goes by itself.
struct LitUp: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let id: String
    let found: Found?
    /// None for one in parts, which are each a `RingedPart`.
    let outline: MessageOutline?
    @State private var ringed = false
    @State private var nudged = false

    func body(content: Content) -> some View {
        content
            .environment(\.ringsParts, ringed && outline == nil)
            .overlay {
                if ringed, let outline {
                    Ring(outline: outline, closesIn: !reduceMotion)
                        .transition(.asymmetric(insertion: .identity, removal: .opacity))
                }
            }
            .modifier(Nudge(by: nudged ? 1 : 0))
            .onChange(of: found?.id == id, initial: true) { _, on in
                if on { light() }
            }
    }

    private func light() {
        ringed = true
        if !reduceMotion {
            withAnimation(.easeOut(duration: 0.19)) { nudged = true } completion: {
                withAnimation(.easeOut(duration: 0.26)) { nudged = false }
            }
        }
        Task {
            try? await Task.sleep(for: .seconds(reduceMotion ? 2 : 1.34))
            withAnimation(reduceMotion ? nil : .easeOut(duration: 0.95)) { ringed = false }
            // Until it's gone it lies over the messages beside it.
            if !reduceMotion { try? await Task.sleep(for: .seconds(0.95)) }
            if found?.id == id { found?.id = nil }
        }
    }

    fileprivate struct Ring: View {
        let outline: MessageOutline
        let closesIn: Bool
        @State private var there = false

        var body: some View {
            let closed = there || !closesIn
            Around(corners: outline.corners, out: closed ? 5 : 13)
                .stroke(Palette.arrived, lineWidth: Around.line)
                .opacity(closed ? 1 : 0)
                .padding(outline.free)
                .allowsHitTesting(false)
                .onAppear { withAnimation(.easeOut(duration: 0.26)) { there = true } }
        }
    }

    /// The outline again, with its outer edge this far out.
    private struct Around: Shape {
        static let line: CGFloat = 2.5
        let corners: RectangleCornerRadii
        var out: CGFloat

        var animatableData: CGFloat {
            get { out }
            set { out = newValue }
        }

        func path(in rect: CGRect) -> Path {
            let more = out - Self.line / 2
            return UnevenRoundedRectangle(
                topLeadingRadius: corners.topLeading + more, bottomLeadingRadius: corners.bottomLeading + more,
                bottomTrailingRadius: corners.bottomTrailing + more, topTrailingRadius: corners.topTrailing + more, style: .continuous
            ).path(in: rect.insetBy(dx: -more, dy: -more))
        }
    }

    /// A little larger for a moment. A tall one grows by no more than a wide one.
    private struct Nudge: GeometryEffect {
        var by: CGFloat

        var animatableData: CGFloat {
            get { by }
            set { by = newValue }
        }

        func effectValue(size: CGSize) -> ProjectionTransform {
            let scale = 1 + by * min(0.045, 14 / max(size.width, size.height, 1))
            let (x, y) = (size.width / 2, size.height / 2)
            return ProjectionTransform(CGAffineTransform(translationX: x, y: y).scaledBy(x: scale, y: scale).translatedBy(x: -x, y: -y))
        }
    }
}

/// That message's row lies over the ones beside it, which the ring reaches over.
struct OverOthers: ViewModifier {
    let id: String
    let found: Found

    func body(content: Content) -> some View {
        content.zIndex(found.id == id ? 1 : 0)
    }
}
