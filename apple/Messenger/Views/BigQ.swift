import SwiftUI

/// The ground of the card at the top of You: matte black with a fine grain,
/// and the app's Q engraved in it, polished, with a light going round. Your
/// ink can run into it. Android has the same (BigQ.kt).
struct BigQ: View {
    /// The ink at its brightest, a light and a deep one, and one beside them.
    let colors: [Color]
    /// How much of the letter is cut, and how far the ink has come in it, each
    /// from 0 to 1: round the ring, then down the tail.
    let cut: CGFloat
    let ink: CGFloat
    let still: Bool
    /// How much further down the Q is, on something taller than the card.
    var down: CGFloat = 0

    private static let radius: CGFloat = 124

    private static func middle(_ rect: CGRect, down: CGFloat) -> CGPoint {
        CGPoint(x: rect.maxX - 115, y: rect.minY + 30 + down)
    }

    var body: some View {
        let around = Letter(cut: cut, around: true, down: down)
        ZStack {
            Floor(colors: colors, ink: ink, still: still, down: down)
            around
                .fill(LinearGradient(colors: [Color(rgb: 0x19191C), Color(rgb: 0x0B0B0D)], startPoint: .topLeading, endPoint: .bottomTrailing), style: Letter.fill)
                // Without this, the shadow is that of a card with no hole.
                .compositingGroup()
                // The card is thick, so the cut is deep.
                .shadow(color: .black.opacity(0.75), radius: 4, y: 3)
            if let grain = Self.grain {
                around.fill(ImagePaint(image: grain), style: Letter.fill)
            }
            Letter(cut: cut, down: down)
                .stroke(LinearGradient(colors: [.white.opacity(0.05), .white.opacity(0.5)], startPoint: .top, endPoint: .bottom), lineWidth: 0.7)
        }
        .accessibilityHidden(true)
    }

    /// The Q as on the app's icon (scripts/app-icons.py), in its own units, or
    /// all that's around it.
    struct Letter: Shape {
        var cut: CGFloat
        var around = false
        var down: CGFloat = 0
        var animatableData: CGFloat { get { cut } set { cut = newValue } }

        static let fill = FillStyle(eoFill: true)

        func path(in rect: CGRect) -> Path {
            guard around else { return letter(in: rect) }
            var path = Path(rect.insetBy(dx: -40, dy: -40))
            path.addPath(letter(in: rect))
            return path
        }

        private func letter(in rect: CGRect) -> Path {
            guard cut > 0 else { return Path() }
            let middle = BigQ.middle(rect, down: down), unit = BigQ.radius / 44.535
            func point(_ d: CGFloat) -> CGPoint { CGPoint(x: middle.x + d * unit, y: middle.y + d * unit) }
            // From where the tail is, all the way round.
            let round = min(cut / 0.8, 1)
            let ring = Path { $0.addArc(center: middle, radius: 38.04 * unit, startAngle: .degrees(45), endAngle: .degrees(45 + 359.99 * round), clockwise: false) }
                .strokedPath(StrokeStyle(lineWidth: 12.99 * unit, lineCap: round < 1 ? .round : .butt))
            let out = (cut - 0.7) / 0.3
            guard out > 0 else { return ring }
            let tail = Path { $0.move(to: point(15.78)); $0.addLine(to: point(15.78 + 24.34 * out)) }
            return ring.union(tail.strokedPath(StrokeStyle(lineWidth: 14.7 * unit, lineCap: .round)))
        }
    }

    /// What's at the bottom of the cut: polished black, or the ink.
    private struct Floor: View, Animatable {
        let colors: [Color]
        var ink: CGFloat
        let still: Bool
        let down: CGFloat
        var animatableData: CGFloat { get { ink } set { ink = newValue } }

        /// Black, with a bright spot and a dimmer one across from it.
        private static let shine = Gradient(stops: [(0x08080A, 0), (0x3C3C43, 0.11), (0x0A0A0C, 0.24), (0x08080A, 0.5), (0x2A2A30, 0.62), (0x08080A, 0.76), (0x08080A, 1)].map {
            Gradient.Stop(color: Color(rgb: $0.0), location: $0.1)
        })
        /// Where each colour of the ink is on the ring, how fast it goes
        /// round, in degrees a second, and how far it reaches.
        private static let places: [(color: Int, angle: Double, pace: Double, reach: CGFloat)] = [
            (1, 215, 18, 0.95), (2, 40, 18, 1.05), (3, 300, -13, 0.72), (2, 130, 23, 0.55),
        ]

        var body: some View {
            TimelineView(.animation(minimumInterval: 1 / 30, paused: still)) { time in
                Canvas { canvas, size in
                    // Whole degrees a second, so nothing jumps after an hour.
                    let t = still ? 0 : time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 3600)
                    let rect = CGRect(origin: .zero, size: size)
                    let middle = BigQ.middle(rect, down: down), radius = BigQ.radius
                    if ink < 1 {
                        canvas.fill(Path(rect), with: .conicGradient(Self.shine, center: middle, angle: .degrees(120 + t * 24)))
                        guard ink > 0 else { return }
                        canvas.clip(to: Letter(cut: ink, down: down).path(in: rect))
                    }
                    canvas.fill(Path(rect), with: .color(colors[0]))
                    for place in Self.places {
                        let angle = (place.angle + t * place.pace) * .pi / 180, reach = place.reach * radius
                        let at = CGPoint(x: middle.x + cos(angle) * radius * 0.9, y: middle.y + sin(angle) * radius * 0.9)
                        let color = colors[place.color]
                        canvas.fill(
                            Path(ellipseIn: CGRect(x: at.x - reach, y: at.y - reach, width: reach * 2, height: reach * 2)),
                            with: .radialGradient(Gradient(colors: [color, color.opacity(0)]), center: at, startRadius: 0, endRadius: reach)
                        )
                    }
                }
            }
        }
    }

    /// Fine white specks, each as clear as the dice say.
    private static let grain: Image? = {
        let side = 192
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        var dice: UInt32 = 7
        for pixel in 0..<side * side {
            dice = dice &* 1_664_525 &+ 1_013_904_223
            let speck = UInt8(pow(Double(dice >> 8) / Double(1 << 24), 1.6) * 0.17 * 255)
            for channel in 0..<4 { pixels[pixel * 4 + channel] = speck }
        }
        guard let data = CGDataProvider(data: Data(pixels) as CFData), let space = CGColorSpace(name: CGColorSpace.sRGB),
              let image = CGImage(
                  width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: side * 4, space: space,
                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: data,
                  decode: nil, shouldInterpolate: true, intent: .defaultIntent
              )
        else { return nil }
        return Image(decorative: image, scale: 2.4)
    }()
}
