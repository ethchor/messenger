import SwiftUI

/// What "Only the people in a chat can read it" opens: what that goes for,
/// and how it works. It's in the app, so it's there offline too. What it says
/// is in docs/ARCHITECTURE.md ("What the server learns"); keep them the same.
/// The Android app has the same (PrivacySheet.kt).
struct PrivacySheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var explains = false

    var body: some View {
        ScrollView {
            Group {
                if explains { how } else { what }
            }
            .padding(.horizontal, 20)
            .padding(.top, 22)
            .padding(.bottom, Kit.sheetEnd)
        }
        .fittedSheet()
    }

    private var what: some View {
        VStack(spacing: 0) {
            LockedBubbles().padding(.top, 12)
            Text("Only the people in a chat can read it")
                .font(.display(27, weight: 700))
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 16)
                .accessibilityAddTraits(.isHeader)
            Text("Your phone locks everything before it leaves. Not even we can open it. That goes for:")
                .font(.system(size: 15))
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 8)
                .padding(.bottom, 14)
            VStack(alignment: .leading, spacing: 12) {
                thing("message.fill", Palette.tileYellow, "Messages and voice notes")
                thing("phone.fill", Palette.tileMint, "Voice and video calls")
                thing("photo.fill", Palette.tilePeach, "Photos, videos and files")
                thing("location.fill", Palette.tileLavender, "Where you are, when you share it")
                thing("person.fill", Palette.tileSky, "Your profile and group names")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button { withAnimation(.easeOut(duration: 0.2)) { explains = true } } label: {
                Text("See how it works").frame(maxWidth: .infinity)
            }
            .buttonStyle(MarigoldButtonStyle())
            .padding(.top, 20)
        }
        .foregroundStyle(Palette.text)
        .overlay(alignment: .topTrailing) {
            round("xmark", "Close") { dismiss() }
        }
    }

    private var how: some View {
        VStack(spacing: 0) {
            ZStack {
                Text("How it works").font(.display(22)).accessibilityAddTraits(.isHeader)
                HStack {
                    round("chevron.left", "Back") { withAnimation(.easeOut(duration: 0.2)) { explains = false } }
                    Spacer()
                }
            }
            MessageTrip().padding(.top, 18)
            KitSeparator().padding(.vertical, 14)
            VStack(alignment: .leading, spacing: 14) {
                fact("eye.fill", Palette.tilePeach, "What our server does see",
                     "Your username, your internet address, and when and how much is sent. With notifications on, also who you chat with.")
                fact("checkmark.shield.fill", Palette.tileLavender, "Be sure who it is",
                     "Compare safety numbers with someone in their chat info.")
            }
            if model.hasTerms {
                Button { ServerPage.privacy.open(on: model.serverURL) } label: {
                    Text("Privacy policy")
                        .font(.system(size: 16, weight: .semibold))
                        .frame(maxWidth: .infinity, minHeight: 46)
                        .overlay(Capsule().strokeBorder(Palette.text, lineWidth: 1.5))
                        .contentShape(Capsule())
                }
                .buttonStyle(PressScale())
                .padding(.top, 20)
            }
        }
        .foregroundStyle(Palette.text)
    }

    private func thing(_ icon: String, _ tint: Color, _ words: String) -> some View {
        HStack(spacing: 14) {
            IconTile(systemImage: icon, tint: tint)
            Text(words).font(.system(size: 16)).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func fact(_ icon: String, _ tint: Color, _ title: String, _ words: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            IconTile(systemImage: icon, tint: tint)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 16, weight: .semibold))
                Text(words).font(.system(size: 14)).foregroundStyle(Palette.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private func round(_ icon: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 15, weight: .bold))
                .frame(width: 40, height: 40)
                .overlay(Circle().strokeBorder(Palette.text, lineWidth: 1.5))
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(label)
    }
}

/// Two bubbles, the front one with a padlock on it.
private struct LockedBubbles: View {
    var body: some View {
        Canvas { context, _ in
            let line = StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round)
            func draw(_ path: Path, _ fill: Color) {
                context.fill(path, with: .color(fill))
                context.stroke(path, with: .color(Palette.ink), style: line)
            }
            let back = Path(roundedRect: CGRect(x: 58, y: 8, width: 80, height: 52), cornerRadius: 13)
                .union(tail([CGPoint(x: 106, y: 58), CGPoint(x: 123, y: 58), CGPoint(x: 123, y: 74)]))
            draw(back, Palette.tileLavender)
            let front = Path(roundedRect: CGRect(x: 11, y: 20, width: 92, height: 54), cornerRadius: 14)
                .union(tail([CGPoint(x: 29, y: 72), CGPoint(x: 48, y: 72), CGPoint(x: 29, y: 90)]))
            draw(front, Palette.marigold)
            var shackle = Path()
            shackle.move(to: CGPoint(x: 48, y: 47))
            shackle.addLine(to: CGPoint(x: 48, y: 39))
            shackle.addArc(center: CGPoint(x: 57, y: 39), radius: 9, startAngle: .degrees(180), endAngle: .degrees(0), clockwise: false)
            shackle.addLine(to: CGPoint(x: 66, y: 47))
            context.stroke(shackle, with: .color(Palette.ink), style: StrokeStyle(lineWidth: 4, lineCap: .round))
            context.fill(Path(roundedRect: CGRect(x: 42, y: 45, width: 30, height: 22), cornerRadius: 5), with: .color(Palette.ink))
            context.fill(Path(ellipseIn: CGRect(x: 54, y: 53, width: 6, height: 6)), with: .color(Palette.marigold))
        }
        .frame(width: 150, height: 96)
        .scaleEffect(1.2)
        .frame(width: 180, height: 115)
        .accessibilityHidden(true)
    }

    private func tail(_ points: [CGPoint]) -> Path {
        var path = Path()
        path.addLines(points)
        path.closeSubpath()
        return path
    }
}

/// A message on its way: written on our phone, gibberish past the server, and
/// readable again on a friend's. The server peeks when it's tapped. Without
/// motion it stands still at the server, and all three lines are there.
private struct MessageTrip: View {
    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var start = Date.now
    @State private var peeks = 0

    private static let length = 8.0
    private static let steps = [
        "You write it, and your phone locks it.",
        "Our server passes it on. All it gets is gibberish.",
        "Only your friend's phone can open it.",
    ]
    private static let excuses = ["“x7#kQ!2f? No idea.”", "“Still no idea.”", "“I just carry them.”"]

    var body: some View {
        VStack(spacing: 8) {
            if reduceMotion {
                stage(at: 0.5)
                VStack(spacing: 4) { ForEach(Self.steps, id: \.self) { Text($0) } }
                    .font(.system(size: 14))
                    .multilineTextAlignment(.center)
            } else {
                TimelineView(.animation) { time in
                    let t = time.date.timeIntervalSince(start).truncatingRemainder(dividingBy: Self.length) / Self.length
                    VStack(spacing: 8) {
                        stage(at: t)
                        ZStack {
                            ForEach(0..<3, id: \.self) { i in
                                Text(Self.steps[i]).opacity(i == Self.step(t) ? 1 : 0)
                            }
                        }
                        .font(.system(size: 15, weight: .medium))
                        .multilineTextAlignment(.center)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(Self.steps.joined(separator: " "))
                    }
                }
            }
            Text(peeks == 0 ? "Tap the server to let it peek" : Self.excuses[(peeks - 1) % Self.excuses.count])
                .font(.system(size: 13))
                .foregroundStyle(Palette.secondary)
        }
    }

    private static func step(_ t: Double) -> Int { t < 0.24 ? 0 : t < 0.79 ? 1 : 2 }

    /// From 0 on our phone to 2 on theirs, with a rest at each.
    private static func place(_ t: Double) -> Double {
        func ease(_ from: Double, _ to: Double) -> Double {
            let x = min(max((t - from) / (to - from), 0), 1)
            return x * x * (3 - 2 * x)
        }
        return ease(0.22, 0.42) + ease(0.58, 0.76)
    }

    private func stage(at t: Double) -> some View {
        let locked = t > 0.22 && t < 0.79
        // The friend is a dog, unless we are.
        let friend: AvatarDrawing = model.myProfile?.avatar == AvatarDrawing.dog.rawValue ? .fox : .dog
        return VStack(spacing: 6) {
            ZStack(alignment: .topLeading) {
                Path { path in
                    path.move(to: CGPoint(x: 92, y: 148))
                    path.addLine(to: CGPoint(x: 208, y: 148))
                }
                .stroke(Palette.secondary, style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: [1, 8]))
                phone(Palette.tileMint) { MyAvatar(size: 46) }.offset(x: 22, y: 54)
                phone(Palette.tileSky) { AvatarFace(drawing: friend, ink: .teal, letter: "", size: 46) }.offset(x: 210, y: 54)
                Button { withAnimation(.spring(duration: 0.3)) { peeks += 1 } } label: { ServerFace(puzzled: peeks > 0) }
                    .buttonStyle(PressScale())
                    .accessibilityLabel("Let the server peek")
                    .offset(x: 112, y: 62)
                message(locked: locked).offset(x: 92 * Self.place(t))
                    .accessibilityHidden(true)
                    .allowsHitTesting(false)
            }
            .frame(width: 300, height: 164, alignment: .topLeading)
            HStack(spacing: 0) {
                Text("You").frame(width: 112)
                Text("Our server").frame(width: 76)
                Text("Your friend").frame(width: 112)
            }
            .font(.system(size: 12))
            .foregroundStyle(Palette.secondary)
            .accessibilityHidden(true)
        }
    }

    private func phone(_ tint: Color, @ViewBuilder face: () -> some View) -> some View {
        RoundedRectangle(cornerRadius: 15, style: .continuous).fill(tint)
            .overlay(RoundedRectangle(cornerRadius: 15, style: .continuous).strokeBorder(Palette.ink, lineWidth: 2))
            .overlay { face().offset(y: -4) }
            .overlay(alignment: .bottom) { Capsule().fill(Palette.ink).frame(width: 18, height: 2.5).padding(.bottom, 9) }
            .frame(width: 68, height: 108)
            .accessibilityHidden(true)
    }

    private func message(locked: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        return Group {
            if locked {
                HStack(spacing: 5) {
                    Image(systemName: "lock.fill").font(.system(size: 11))
                    Text(verbatim: "x7#kQ!2f")
                }
                .foregroundStyle(Palette.marigold)
            } else {
                Text("See you at 8!").foregroundStyle(Palette.ink)
            }
        }
        .font(.system(size: 13, weight: .semibold))
        .frame(width: 112, height: 36)
        .background(shape.fill(locked ? Palette.ink : Palette.marigold))
        .overlay(shape.strokeBorder(locked ? Color(light: 0x141414, dark: 0x2E2E33) : Palette.ink, lineWidth: 2))
    }
}

/// The server, half asleep. It frowns once it has tried to peek.
private struct ServerFace: View {
    let puzzled: Bool

    var body: some View {
        Canvas { context, _ in
            let line = StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round)
            let ink = GraphicsContext.Shading.color(Palette.ink)
            let box = Path(roundedRect: CGRect(x: 4, y: 4, width: 68, height: 92), cornerRadius: 14)
            context.fill(box, with: .color(Palette.tileLavender))
            context.stroke(box, with: ink, style: line)
            for x in [16.0, 44.0] {
                var lid = Path()
                lid.move(to: CGPoint(x: x, y: 32))
                lid.addLine(to: CGPoint(x: x + 16, y: 32))
                context.stroke(lid, with: ink, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                context.fill(Path(ellipseIn: CGRect(x: x + 4, y: 32, width: 8, height: 8)), with: ink)
            }
            var mouth = Path()
            mouth.move(to: CGPoint(x: 31, y: puzzled ? 57 : 54))
            mouth.addQuadCurve(to: CGPoint(x: 45, y: puzzled ? 57 : 54), control: CGPoint(x: 38, y: puzzled ? 48 : 54))
            context.stroke(mouth, with: ink, style: line)
            for y in [72.0, 84.0] {
                var slot = Path()
                slot.move(to: CGPoint(x: 14, y: y))
                slot.addLine(to: CGPoint(x: 62, y: y))
                context.stroke(slot, with: ink, style: line)
            }
        }
        .frame(width: 76, height: 100)
        .contentShape(Rectangle())
    }
}
