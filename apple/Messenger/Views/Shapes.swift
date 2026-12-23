import SwiftUI

/// Our own drawings. The first ten each mean something; the rest are there to
/// pick for a pinned chat. They pop in with a little overshoot, idle in their
/// own way, and squash when tapped. They're decoration only: hidden from
/// VoiceOver, never behind text. Android's Shapes.kt has the same.
///
/// A picked one is stored under its name here, so these don't change.
enum ShapeKind: String, CaseIterable {
    /// People you love: pinned one-to-one chats, an empty chat list.
    case heart
    /// Something new: welcome, the splash, your profile card.
    case sparkle
    /// Activity: a pinned chat with unread messages.
    case bolt
    /// On the move: live location.
    case squiggle
    /// Quiet: muted chats, vanish mode.
    case moon
    /// A group.
    case clover
    /// Asterisk: welcome and the splash.
    case star
    /// Talk: an empty chat.
    case bubble
    /// Sealed: end-to-end encryption, linked devices.
    case seal
    /// Spare: places with nothing yet.
    case pebble

    // To pick for a pinned chat.
    case flower, code, flame, sun, cloud, crown, music, paw, cup, leaf, game
    case rocket, smile, planet, ghost, gem, house, briefcase, plane, book, ball, gift
    case car, palm, beach, mountain

    /// The SVG path, in a 100 × 100 box.
    var path: String {
        switch self {
        case .heart: "M50 90C47 90 6 66 6 35C6 18 18 8 31 8C40 8 46 13 50 21C54 13 60 8 69 8C82 8 94 18 94 35C94 66 53 90 50 90Z"
        case .sparkle: "M50 4C53 33 67 47 96 50C67 53 53 67 50 96C47 67 33 53 4 50C33 47 47 33 50 4Z"
        case .bolt: "M60 6L22 56H47L39 94L79 40H54L62 6Z"
        case .squiggle: "M10 64C18 36 32 32 38 52C44 72 58 74 64 50C70 26 84 24 90 40"
        case .moon: "M62 6A45 45 0 1 0 94 62A34 34 0 0 1 62 6Z"
        case .clover: "M50 26A24 24 0 1 1 74 50A24 24 0 1 1 50 74A24 24 0 1 1 26 50A24 24 0 1 1 50 26Z"
        case .star: "M50 12V88M12 50H88M23 23L77 77M77 23L23 77"
        case .bubble: "M50 10C76 10 93 26 93 46C93 66 76 81 52 81C46 81 40 80 35 78L15 89L20 70C12 63 7 55 7 46C7 26 24 10 50 10Z"
        case .seal: "M50 10Q63.7 -1.1 70 15.4Q87.4 12.6 84.6 30Q101.1 36.3 90 50Q101.1 63.7 84.6 70Q87.4 87.4 70 84.6Q63.7 101.1 50 90Q36.3 101.1 30 84.6Q12.6 87.4 15.4 70Q-1.1 63.7 10 50Q-1.1 36.3 15.4 30Q12.6 12.6 30 15.4Q36.3 -1.1 50 10Z"
        case .pebble: "M53 8C79 9 94 27 92 51C90 76 71 92 46 92C22 92 8 75 8 52C9 27 27 7 53 8Z"
        case .flower: "M31.3 17.6A19.5 19.5 0 0 1 68.7 17.6A19.5 19.5 0 0 1 87.5 50A19.5 19.5 0 0 1 68.7 82.4A19.5 19.5 0 0 1 31.3 82.4A19.5 19.5 0 0 1 12.5 50A19.5 19.5 0 0 1 31.3 17.6Z"
        case .code: "M32 28L10 50L32 72M68 28L90 50L68 72M57 17L43 83"
        case .flame: "M53 4C57 24 83 36 83 63C83 83 68 96 50 96C32 96 17 83 17 64C17 49 26 41 30 28C38 33 42 40 43 47C51 37 56 23 53 4Z"
        case .sun: "M50 25A25 25 0 1 1 50 75A25 25 0 1 1 50 25Z"
        case .cloud: "M27 80C14 80 5 71 5 60C5 49 13 41 24 40C27 25 39 15 54 15C71 15 83 27 85 43C92 45 96 52 96 60C96 72 87 80 76 80Z"
        case .crown: "M11 32L31 49L50 17L69 49L89 32L81 79H19Z"
        case .music: "M35 24L85 12V68A14 14 0 1 1 74 54.4V32L46 38.6V78A14 14 0 1 1 35 64.4Z"
        case .paw: "M17 37A10 10 0 1 1 17 57A10 10 0 1 1 17 37ZM37 13.5A11.5 11.5 0 1 1 37 36.5A11.5 11.5 0 1 1 37 13.5ZM63 13.5A11.5 11.5 0 1 1 63 36.5A11.5 11.5 0 1 1 63 13.5ZM83 37A10 10 0 1 1 83 57A10 10 0 1 1 83 37ZM50 48C64 48 79 64 79 77C79 87 71 92 62 89.5C55 87.5 45 87.5 38 89.5C29 92 21 87 21 77C21 64 36 48 50 48Z"
        case .cup: "M14 40H74V64C74 79 64 89 50 89H38C24 89 14 79 14 64Z"
        case .leaf: "M89 10C92 52 77 87 41 87C22 87 11 75 11 58C11 27 48 13 89 10Z"
        case .game: "M30 27H70C87 27 97 44 97 64C97 77 91 83 83 83C75 83 70 76 64 69H36C30 76 25 83 17 83C9 83 3 77 3 64C3 44 13 27 30 27Z"
        case .rocket: "M50 4C67 17 73 36 70 58L85 72V87L66 79H34L15 87V72L30 58C27 36 33 17 50 4Z"
        case .smile: "M50 6A44 44 0 1 1 50 94A44 44 0 1 1 50 6Z"
        case .planet: "M50 21A29 29 0 1 1 50 79A29 29 0 1 1 50 21Z"
        case .ghost: "M50 7C72 7 87 24 87 46V88C87 93 82 95 78 91L69 83L60 91C57 94 54 93 50 89C46 93 43 94 40 91L31 83L22 91C18 95 13 93 13 88V46C13 24 28 7 50 7Z"
        case .gem: "M29 15H71L93 41L50 91L7 41Z"
        case .house: "M50 11L91 46H79V86H21V46H9Z"
        case .briefcase: "M12 35H88V81H12Z"
        case .plane: "M7 47L93 8L63 91L46 58Z"
        case .book: "M50 25C40 15 23 13 8 15V79C23 77 40 79 50 88C60 79 77 77 92 79V15C77 13 60 15 50 25Z"
        case .ball: "M50 7A43 43 0 1 1 50 93A43 43 0 1 1 50 7Z"
        case .gift: "M14 42H86V88H14Z"
        case .car: "M8 64C8 53 14 49 25 47L34 32C37 27 41 25 47 25H61C67 25 71 27 74 32L82 46C91 48 94 53 94 61V67C94 72 91 74 87 74H15C10 74 8 72 8 67Z"
        case .palm: "M52 35C41 22 20 23 7 43C22 36 39 36 53 41ZM50 37C46 19 29 8 12 14C27 18 39 27 47 40ZM51 35C62 22 83 23 96 43C81 36 64 36 50 41ZM53 37C57 19 74 8 91 14C76 18 64 27 56 40ZM46 38C41 25 45 11 55 3C59 14 60 27 56 39Z"
        case .beach: "M13.5 56.5C6.9 33.4 18.1 14.6 39.3 8.5C60.4 2.4 79.9 12.5 86.5 35.5C78.8 30.5 72.1 32.4 68.3 40.8C60.6 35.7 53.8 37.6 50 46C42.3 40.9 35.6 42.9 31.7 51.2C24 46.2 17.3 48.1 13.5 56.5Z"
        case .mountain: "M5 81L35 27C37 23 41 23 43 27L56 49L64 37C66 34 69 34 71 37L95 81C97 85 95 88 91 88H9C5 88 3 85 5 81Z"
        }
    }

    /// Light, middle and deep stops of the body gradient, then the shade.
    var colors: (light: UInt32, mid: UInt32, deep: UInt32, shade: UInt32) {
        switch self {
        case .heart: (0xFFE0EE, 0xFF86BE, 0xEE3A8C, 0xB8125F)
        case .sparkle: (0xFFF6C4, 0xFFD84A, 0xFFA21F, 0xE86A00)
        case .bolt: (0xFFF3A6, 0xFFC524, 0xFF7A1A, 0xD94E00)
        case .squiggle: (0x86E3FF, 0x8F86FF, 0xFF7CCF, 0x5B3FD6)
        case .moon: (0xF1ECFF, 0xB4A4FF, 0x6A57E8, 0x3E2DB3)
        case .clover: (0xDDFFF3, 0x5EE3C1, 0x0E9F9A, 0x06706C)
        case .star: (0xFFE0DF, 0xFF7A7A, 0xE0313F, 0xA3111E)
        case .bubble: (0xE6F5FF, 0x7FC8FF, 0x3B7CFF, 0x1F4FD1)
        case .seal: (0xE2FFD3, 0x63E08F, 0x0FA968, 0x07734A)
        case .pebble: (0xFFE6DA, 0xFF9F7E, 0xF0582F, 0xB8350F)
        case .flower: (0xFFE6F3, 0xFF9FCE, 0xF0559B, 0xB51F66)
        case .code: (0xD6FBFF, 0x4FD5F2, 0x0E8FD6, 0x075E9C)
        case .flame: (0xFFF1A8, 0xFFB02E, 0xF4511E, 0xB3260B)
        case .sun: (0xFFF8CF, 0xFFD748, 0xFFA31F, 0xE86A00)
        case .cloud: (0xE4EFFF, 0xBFDAFF, 0x7FAFF5, 0x4F7FD0)
        case .crown: (0xFFF7C9, 0xFFD34D, 0xF2A100, 0xB87300)
        case .music: (0xFFE3FA, 0xFF8BE0, 0xC03BE8, 0x7E1BA8)
        case .paw: (0xFFEEDC, 0xF4B882, 0xCB763C, 0x8A4518)
        case .cup: (0xFFF4E8, 0xF0C49A, 0xC07A42, 0x7A4319)
        case .leaf: (0xF0FFD9, 0x9FE65E, 0x3FA82B, 0x226E17)
        case .game: (0xECE9FF, 0x9A96FF, 0x4A3FE0, 0x2A2099)
        case .rocket: (0xFFE6E3, 0xFF8F80, 0xE8402F, 0xA81E12)
        case .smile: (0xFFF9CF, 0xFFDF55, 0xFFAF22, 0xE07A00)
        case .planet: (0xFFECF7, 0xDBA3FF, 0x7A4BE8, 0x43209E)
        case .ghost: (0xDFE2F7, 0xD9DCF5, 0xA6ABDF, 0x6C70AE)
        case .gem: (0xE6FDFF, 0x84E7F7, 0x22A6DC, 0x0C6699)
        case .house: (0xFFF1E4, 0xFFBF92, 0xEF6C3B, 0xA83C14)
        case .briefcase: (0xF8E9DA, 0xD3A074, 0x8F5A2B, 0x573112)
        case .plane: (0xE9F6FF, 0x8FD0FF, 0x2E8BF0, 0x1757B0)
        case .book: (0xE3FFF7, 0x74E6CB, 0x159E8E, 0x07645C)
        case .ball: (0xFFEAD2, 0xFFAE5C, 0xEE6F1F, 0xA8430A)
        case .gift: (0xFFE7F0, 0xFF8FB1, 0xE23A6E, 0x9C1743)
        case .car: (0xFFDDD6, 0xFF8672, 0xE33A2C, 0x9B1B14)
        case .palm: (0xE6FFD6, 0x7FDD6B, 0x1F9E54, 0x0E6636)
        case .beach: (0xFFE0DC, 0xFF8A7D, 0xEE4B4B, 0xA81F2C)
        case .mountain: (0xE4E8FF, 0x9BA8F0, 0x5563C8, 0x2C3782)
        }
    }

    /// The order in the picker, six to a row: feelings, trips, work and play,
    /// home, nature, and the rest.
    static let picks: [ShapeKind] = [
        .heart, .flower, .smile, .sparkle, .star, .moon,
        .car, .palm, .beach, .mountain, .plane, .sun,
        .code, .briefcase, .book, .rocket, .game, .ball,
        .house, .cup, .gift, .music, .crown, .gem,
        .flame, .leaf, .cloud, .paw, .clover, .planet,
        .bolt, .ghost, .bubble, .seal, .squiggle, .pebble,
    ]

    /// What VoiceOver calls it in the picker.
    var title: String {
        switch self {
        case .bolt: "Lightning"
        case .bubble: "Speech bubble"
        case .cup: "Coffee"
        case .palm: "Palm tree"
        case .paw: "Paw"
        case .plane: "Paper plane"
        case .seal: "Badge"
        default: rawValue.capitalized
        }
    }

    /// Stroked shapes draw a line; the rest are filled.
    var strokeWidth: CGFloat? {
        switch self {
        case .squiggle: 15
        case .star: 12
        case .code: 11.5
        default: nil
        }
    }

    /// Filled shapes with their corners rounded: how wide a line around them does it.
    var rounding: CGFloat? {
        switch self {
        case .bolt: 9
        case .crown: 9
        case .music: 3
        case .cup: 6
        case .rocket: 3
        case .gem: 6
        case .house: 7
        case .briefcase: 10
        case .plane: 7
        case .book: 3
        case .gift: 6
        case .palm: 3
        case .beach: 2
        default: nil
        }
    }

    /// What's drawn on the body: a line where it has a width, else filled.
    struct Detail {
        let path: Path
        let color: Color
        let width: CGFloat?

        init(_ d: String, _ rgb: UInt32, opacity: Double = 1, width: CGFloat? = nil) {
            path = SVGPath.parse(d)
            color = Color(rgb: rgb).opacity(opacity)
            self.width = width
        }
    }

    private var drawnDetails: [Detail] {
        switch self {
        case .flower: [
            Detail("M50 37A13 13 0 1 1 50 63A13 13 0 1 1 50 37Z", 0xFFD84A),
        ]
        case .flame: [
            Detail("M52 57C56 65 66 69 66 79C66 88 59 93 50 93C41 93 34 88 34 80C34 71 47 68 52 57Z", 0xFFF3B0, opacity: 0.9),
        ]
        case .sun: [
            Detail("M50 14.5L50 6M75.1 24.9L81.1 18.9M85.5 50L94 50M75.1 75.1L81.1 81.1M50 85.5L50 94M24.9 75.1L18.9 81.1M14.5 50L6 50M24.9 24.9L18.9 18.9", 0xFFB52E, width: 8.5),
        ]
        case .crown: [
            Detail("M26 68H74", 0xFFFFFF, opacity: 0.6, width: 5),
            Detail("M50 45.5A4.5 4.5 0 1 1 50 54.5A4.5 4.5 0 1 1 50 45.5Z", 0xE2466B),
        ]
        case .cup: [
            Detail("M77 48H80C88 48 92 52 92 58C92 66 86 71 76 71", 0xD9975F, width: 7.5),
            Detail("M34 28C30 22 38 18 34 11M54 28C50 22 58 18 54 11", 0xC9A78C, opacity: 0.9, width: 5),
        ]
        case .leaf: [
            Detail("M20 90C32 66 47 47 68 33", 0xFFFFFF, opacity: 0.6, width: 5),
        ]
        case .game: [
            Detail("M30 40V58M21 49H39", 0xFFFFFF, opacity: 0.9, width: 6.5),
            Detail("M64 50A5 5 0 1 1 64 60A5 5 0 1 1 64 50ZM75 38A5 5 0 1 1 75 48A5 5 0 1 1 75 38Z", 0xFFFFFF, opacity: 0.9),
        ]
        case .rocket: [
            Detail("M50 30A10 10 0 1 1 50 50A10 10 0 1 1 50 30Z", 0xD8F1FF),
            Detail("M41 84C41 92 50 98 50 98C50 98 59 92 59 84Z", 0xFFB52E),
        ]
        case .smile: [
            Detail("M35 36.5A5.5 5.5 0 1 1 35 47.5A5.5 5.5 0 1 1 35 36.5ZM65 36.5A5.5 5.5 0 1 1 65 47.5A5.5 5.5 0 1 1 65 36.5Z", 0x4A2A00),
            Detail("M29 60C36 75 64 75 71 60", 0x4A2A00, width: 6.5),
        ]
        case .planet: [
            Detail("M24 38C10 48 3 58 7 64C13 73 42 66 66 52C89 39 99 26 94 19C91 14 82 15 71 20", 0xFFD07A, width: 7),
        ]
        case .ghost: [
            Detail("M37 37A6 6 0 1 1 37 49A6 6 0 1 1 37 37ZM63 37A6 6 0 1 1 63 49A6 6 0 1 1 63 37ZM50 54A5 5 0 1 1 50 64A5 5 0 1 1 50 54Z", 0x37335E),
        ]
        case .gem: [
            Detail("M8 41H92M30 15L37 41L50 90L63 41L70 15", 0xFFFFFF, opacity: 0.6, width: 3),
        ]
        case .house: [
            Detail("M41 88V67C41 58 59 58 59 67V88Z", 0xFFF4E6, opacity: 0.95),
        ]
        case .briefcase: [
            Detail("M36 28V24C36 19 39 17 43 17H57C61 17 64 19 64 24V28", 0x9A6334, width: 7),
            Detail("M9 56H91", 0x573112, opacity: 0.45, width: 4),
            Detail("M45 50H55V62H45Z", 0xFFE3A3),
        ]
        case .plane: [
            Detail("M46 58L91 10", 0xFFFFFF, opacity: 0.75, width: 4),
        ]
        case .book: [
            Detail("M50 27V85", 0x07645C, opacity: 0.5, width: 4),
            Detail("M19 34C26 33 33 34 39 37M19 50C26 49 33 50 39 53M81 34C74 33 67 34 61 37M81 50C74 49 67 50 61 53", 0xFFFFFF, opacity: 0.75, width: 4),
        ]
        case .ball: [
            Detail("M8 50H92M50 8V92M21 20C38 36 38 64 21 80M79 20C62 36 62 64 79 80", 0x6B2A06, opacity: 0.75, width: 4),
        ]
        case .gift: [
            Detail("M11 36H89", 0xF7618F, width: 14),
            Detail("M50 32V90", 0xFFE08A, width: 9),
            Detail("M50 28C40 6 20 10 27 22C31 29 44 28 50 28C56 28 69 29 73 22C80 10 60 6 50 28Z", 0xFFD24F, width: 6),
        ]
        case .car: [
            Detail("M37 46L43.5 35C44.5 33 46 32.5 48 32.5H53V46ZM59 46V32.5H61C64 32.5 66 33 67.5 35.5L73.5 46Z", 0xDDF3FF),
            Detail("M29 63.5A10.5 10.5 0 1 1 29 84.5A10.5 10.5 0 1 1 29 63.5ZM73 63.5A10.5 10.5 0 1 1 73 84.5A10.5 10.5 0 1 1 73 63.5Z", 0x2B2A33),
            Detail("M29 70A4 4 0 1 1 29 78A4 4 0 1 1 29 70ZM73 70A4 4 0 1 1 73 78A4 4 0 1 1 73 70Z", 0xDADAE4),
            Detail("M88 53.8A3.2 3.2 0 1 1 88 60.2A3.2 3.2 0 1 1 88 53.8Z", 0xFFE08A),
        ]
        case .palm: [
            Detail("M52 42C57 56 56 74 49 90", 0xB9793F, width: 7.5),
            Detail("M46 38A5 5 0 1 1 46 48A5 5 0 1 1 46 38ZM57 39A5 5 0 1 1 57 49A5 5 0 1 1 57 39Z", 0x7A4A24),
            Detail("M16 94C26 83 74 83 86 94Z", 0xFFD487),
        ]
        case .beach: [
            Detail("M31.7 51.2C27.7 33.7 30.6 18.3 39.3 8.5C41.9 21.3 46.1 32.5 50 46C42.3 40.9 35.6 42.9 31.7 51.2ZM68.3 40.8C62.3 23.7 51.8 12.2 39.3 8.5C60.4 2.4 79.9 12.5 86.5 35.5C78.8 30.5 72.1 32.4 68.3 40.8Z", 0xFFFFFF, opacity: 0.88),
            Detail("M50.3 47L63 91.2", 0xB9793F, width: 5),
            Detail("M5 95C22 81 78 81 95 95Z", 0xFFD487),
        ]
        case .mountain: [
            Detail("M26.5 42L35 27C37 23 41 23 43 27L52 42L46 39L40 46L33 39Z", 0xFFFFFF, opacity: 0.95),
            Detail("M77 9A9 9 0 1 1 77 27A9 9 0 1 1 77 9Z", 0xFFC93F),
        ]
        default: []
        }
    }

    fileprivate static var detailed: [ShapeKind: [Detail]] = [:]
    var details: [Detail] {
        if let d = Self.detailed[self] { return d }
        let d = drawnDetails
        Self.detailed[self] = d
        return d
    }

    fileprivate static var parsed: [ShapeKind: Path] = [:]
    var unitPath: Path {
        if let p = Self.parsed[self] { return p }
        var p = SVGPath.parse(path)
        if let w = rounding { p = p.union(p.strokedPath(StrokeStyle(lineWidth: w, lineJoin: .round))) }
        Self.parsed[self] = p
        return p
    }
}

/// One shape: pops in after `delay`, idles, and squashes when tapped.
struct ShapeSticker: View {
    let kind: ShapeKind
    var size: CGFloat = 58
    var delay: Double = 0
    /// Idle phase offset, so neighbours don't move in step.
    var phase: Double = 0
    var tappable = false
    /// Where it pops in from, relative to where it lands.
    var from = CGSize(width: 0, height: 18)
    /// How small it starts.
    var fromScale: CGFloat = 0.01

    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @Environment(\.holdStill) private var holdStill
    private var reduceMotion: Bool { systemReduceMotion || holdStill }
    @State private var shown = false
    @State private var squash = 0

    var body: some View {
        Group {
            if reduceMotion {
                // The squiggle draws itself: all of it.
                ShapeArt(kind: kind, size: size, t: kind == .squiggle ? 2 : 0)
            } else {
                TimelineView(.animation) { context in
                    ShapeArt(kind: kind, size: size, t: context.date.timeIntervalSinceReferenceDate + phase)
                }
            }
        }
        .frame(width: size, height: size)
        .keyframeAnimator(initialValue: CGSize(width: 1, height: 1), trigger: squash) { view, s in
            view.scaleEffect(x: s.width, y: s.height, anchor: .bottom)
        } keyframes: { _ in
            KeyframeTrack(\.width) {
                CubicKeyframe(1.28, duration: 0.14)
                CubicKeyframe(0.84, duration: 0.16)
                CubicKeyframe(1.06, duration: 0.15)
                SpringKeyframe(1, duration: 0.17)
            }
            KeyframeTrack(\.height) {
                CubicKeyframe(0.72, duration: 0.14)
                CubicKeyframe(1.18, duration: 0.16)
                CubicKeyframe(0.95, duration: 0.15)
                SpringKeyframe(1, duration: 0.17)
            }
        }
        .scaleEffect(shown || reduceMotion ? 1 : fromScale, anchor: UnitPoint(x: 0.5, y: 0.6))
        .offset(shown || reduceMotion ? .zero : from)
        .opacity(shown || reduceMotion ? 1 : 0)
        .contentShape(Rectangle())
        .onTapGesture { if tappable { squash += 1 } }
        .allowsHitTesting(tappable)
        .accessibilityHidden(true)
        .onAppear {
            guard !shown else { return }
            withAnimation(.spring(response: 0.55, dampingFraction: 0.55).delay(delay)) { shown = true }
        }
    }
}

/// The drawing itself at time `t`: body gradient, a soft light low-left and
/// a shade top-right, moved by the shape's idle motion.
private struct ShapeArt: View {
    let kind: ShapeKind
    let size: CGFloat
    let t: Double

    var body: some View {
        let m = idle(t)
        Canvas { ctx, canvas in
            let scale = canvas.width / 100
            ctx.scaleBy(x: scale, y: scale)
            let c = kind.colors
            let body = Gradient(stops: [
                .init(color: Color(rgb: c.light), location: 0),
                .init(color: Color(rgb: c.mid), location: 0.5),
                .init(color: Color(rgb: c.deep), location: 1),
            ])
            let light = Gradient(colors: [Color.white.opacity(0.55), Color.white.opacity(0)])
            let shade = Gradient(colors: [Color(rgb: c.shade).opacity(0.42), Color(rgb: c.shade).opacity(0)])
            var path = kind.unitPath
            if kind == .squiggle { path = path.trimmedPath(from: m.trimFrom, to: m.trimTo) }
            let shadings: [GraphicsContext.Shading] = [
                .linearGradient(body, startPoint: CGPoint(x: 8, y: 92), endPoint: CGPoint(x: 92, y: 8)),
                .radialGradient(light, center: CGPoint(x: 30, y: 74), startRadius: 0, endRadius: 46),
                .radialGradient(shade, center: CGPoint(x: 84, y: 16), startRadius: 0, endRadius: 52),
            ]
            for shading in shadings {
                if let w = kind.strokeWidth {
                    ctx.stroke(path, with: shading, style: StrokeStyle(lineWidth: w, lineCap: .round, lineJoin: .round))
                } else {
                    ctx.fill(path, with: shading)
                }
            }
            for detail in kind.details {
                if let w = detail.width {
                    ctx.stroke(detail.path, with: .color(detail.color), style: StrokeStyle(lineWidth: w, lineCap: .round, lineJoin: .round))
                } else {
                    ctx.fill(detail.path, with: .color(detail.color))
                }
            }
        }
        .frame(width: size, height: size)
        .scaleEffect(x: m.sx, y: m.sy, anchor: m.anchor)
        .rotationEffect(.degrees(m.rotation))
        .offset(x: m.dx * size / 58, y: m.dy * size / 58)
        .brightness(m.bright)
    }

    struct Motion {
        var sx: CGFloat = 1, sy: CGFloat = 1, rotation: Double = 0, dx: CGFloat = 0, dy: CGFloat = 0
        var anchor: UnitPoint = .center, bright: Double = 0
        var trimFrom: CGFloat = 0, trimTo: CGFloat = 1
    }

    /// The idle loops from the design, as functions of time.
    private func idle(_ t: Double) -> Motion {
        var m = Motion()
        func phase(_ period: Double) -> Double { (t.truncatingRemainder(dividingBy: period) + period).truncatingRemainder(dividingBy: period) / period }
        func ease(_ x: Double) -> Double { x * x * (3 - 2 * x) }
        func seg(_ p: Double, _ keys: [(Double, Double)]) -> Double {
            for i in 1..<keys.count where p <= keys[i].0 {
                let (p0, v0) = keys[i - 1], (p1, v1) = keys[i]
                return v0 + (v1 - v0) * ease((p - p0) / max(p1 - p0, 0.0001))
            }
            return keys.last!.1
        }
        switch kind {
        case .heart:
            let s = seg(phase(2.6), [(0, 1), (0.1, 1.12), (0.2, 0.97), (0.3, 1.07), (0.45, 1), (1, 1)])
            m.sx = s; m.sy = s; m.anchor = UnitPoint(x: 0.5, y: 0.55)
        case .sparkle:
            let p = phase(3.8)
            m.rotation = seg(p, [(0, 0), (0.58, 0), (0.78, 90), (1, 90)])
            let s = seg(p, [(0, 1), (0.58, 1), (0.78, 1.16), (1, 1)])
            m.sx = s; m.sy = s
        case .bolt:
            let p = phase(3.4)
            let s = seg(p, [(0, 1), (0.76, 1), (0.8, 1.14), (0.85, 0.94), (0.9, 1.05), (1, 1)])
            m.sx = s; m.sy = s
            m.dy = seg(p, [(0, 0), (0.76, 0), (0.8, -4), (0.85, 0), (1, 0)])
            m.bright = seg(p, [(0, 0), (0.76, 0), (0.8, 0.15), (0.9, 0), (1, 0)])
        case .squiggle:
            let p = phase(4.2)
            if p < 0.38 { m.trimTo = CGFloat(ease(p / 0.38)) } else if p > 0.72 { m.trimFrom = CGFloat(ease((p - 0.72) / 0.28)) }
        case .moon:
            m.dy = -6 * sin(.pi * phase(6))
        case .clover:
            let p = phase(3.6)
            m.sx = seg(p, [(0, 1), (0.3, 1.05), (0.6, 0.97), (1, 1)])
            m.sy = seg(p, [(0, 1), (0.3, 0.95), (0.6, 1.04), (1, 1)])
            m.dy = seg(p, [(0, 0), (0.3, 0), (0.6, -4), (1, 0)])
            m.anchor = UnitPoint(x: 0.5, y: 0.9)
        case .star, .seal, .sun, .flower:
            m.rotation = 360 * phase(22)
        case .bubble, .pebble, .house, .book, .mountain:
            let p = sin(.pi * phase(4.6))
            m.sx = 1 + 0.04 * p; m.sy = 1 - 0.03 * p; m.anchor = UnitPoint(x: 0.5, y: 0.9)
        case .code:
            // Three keys, then a rest.
            let s = seg(phase(3.6), [(0, 1), (0.66, 1), (0.7, 0.9), (0.74, 1), (0.78, 0.9), (0.82, 1), (0.86, 0.9), (0.92, 1.05), (1, 1)])
            m.sx = s; m.sy = s
        case .flame:
            let s = seg(phase(1.9), [(0, 1), (0.2, 1.08), (0.4, 0.96), (0.62, 1.05), (0.8, 0.98), (1, 1)])
            m.sy = s; m.sx = 2 - s; m.anchor = UnitPoint(x: 0.5, y: 0.95)
        case .cloud:
            m.dx = 4 * sin(2 * .pi * phase(7)); m.dy = -2 * sin(.pi * phase(5))
        case .ghost, .plane:
            m.dy = -5 * sin(.pi * phase(3.8)); m.rotation = 5 * sin(2 * .pi * phase(5.2))
        case .rocket:
            // Shakes, and goes up.
            let p = phase(3.6)
            m.dy = seg(p, [(0, 0), (0.5, 0), (0.6, 2), (0.76, -8), (1, 0)])
            m.dx = seg(p, [(0, 0), (0.5, 0), (0.53, -1), (0.56, 1), (0.6, -1), (0.64, 0), (1, 0)])
        case .crown, .gift, .cup, .briefcase:
            let p = phase(3.6)
            m.sx = seg(p, [(0, 1), (0.6, 1), (0.68, 1.06), (0.8, 0.97), (0.92, 1.02), (1, 1)])
            m.sy = seg(p, [(0, 1), (0.6, 1), (0.68, 0.93), (0.8, 1.05), (0.92, 0.98), (1, 1)])
            m.dy = seg(p, [(0, 0), (0.68, 0), (0.8, -5), (0.92, 0), (1, 0)])
            m.anchor = UnitPoint(x: 0.5, y: 0.9)
        case .car:
            // Off down the road, over a bump, and back.
            let p = phase(3.4)
            m.dx = seg(p, [(0, 0), (0.3, 5), (0.56, 5), (0.86, -3), (1, 0)])
            m.dy = seg(p, [(0, 0), (0.12, 0), (0.17, -3), (0.24, 0), (0.7, 0), (0.75, -2), (0.8, 0), (1, 0)])
            m.rotation = seg(p, [(0, 0), (0.12, -3), (0.2, 3), (0.28, 0), (0.68, 0), (0.76, 2), (0.84, 0), (1, 0)])
        case .palm, .beach:
            m.rotation = 4 * sin(2 * .pi * phase(4.4)); m.anchor = UnitPoint(x: 0.5, y: 0.92)
        case .music, .leaf:
            m.rotation = 8 * sin(2 * .pi * phase(3.2)); m.anchor = UnitPoint(x: 0.5, y: 0.9)
        case .paw, .game, .smile:
            m.rotation = seg(phase(3.8), [(0, 0), (0.6, 0), (0.68, -10), (0.78, 9), (0.88, -5), (1, 0)])
        case .planet:
            m.rotation = 7 * sin(2 * .pi * phase(6)); m.dy = -3 * sin(.pi * phase(4.4))
        case .gem:
            let p = phase(3.6)
            let s = seg(p, [(0, 1), (0.64, 1), (0.76, 1.09), (1, 1)])
            m.sx = s; m.sy = s
            m.bright = seg(p, [(0, 0), (0.64, 0), (0.76, 0.2), (0.92, 0), (1, 0)])
        case .ball:
            let p = phase(1.8)
            m.dy = seg(p, [(0, 0), (0.24, -9), (0.48, 0), (0.6, -4), (0.72, 0), (1, 0)])
            m.sy = seg(p, [(0, 0.93), (0.1, 1), (0.42, 1), (0.48, 0.92), (0.56, 1), (0.9, 1), (1, 0.93)])
            m.sx = 2 - m.sy; m.anchor = UnitPoint(x: 0.5, y: 0.95)
        }
        return m
    }
}

/// Just enough SVG path to read our shapes: M L H V C Q A Z, absolute.
enum SVGPath {
    static func parse(_ d: String) -> Path {
        var path = Path()
        var tokens: [String] = []
        var number = ""
        func flush() { if !number.isEmpty { tokens.append(number); number = "" } }
        for ch in d {
            if ch.isLetter { flush(); tokens.append(String(ch)) }
            else if ch == "-" { flush(); number = "-" }
            else if ch == " " || ch == "," { flush() }
            else if ch == "." && number.contains(".") { flush(); number = "." }
            else { number.append(ch) }
        }
        flush()
        var i = 0
        var cmd = "M"
        var cur = CGPoint.zero
        var start = CGPoint.zero
        func num() -> CGFloat { defer { i += 1 }; return CGFloat(Double(tokens[i]) ?? 0) }
        while i < tokens.count {
            if let c = tokens[i].first, c.isLetter { cmd = tokens[i]; i += 1; if cmd == "Z" { path.closeSubpath(); cur = start; continue } }
            switch cmd {
            case "M": cur = CGPoint(x: num(), y: num()); start = cur; path.move(to: cur); cmd = "L"
            case "L": cur = CGPoint(x: num(), y: num()); path.addLine(to: cur)
            case "H": cur.x = num(); path.addLine(to: cur)
            case "V": cur.y = num(); path.addLine(to: cur)
            case "C":
                let c1 = CGPoint(x: num(), y: num()), c2 = CGPoint(x: num(), y: num())
                cur = CGPoint(x: num(), y: num()); path.addCurve(to: cur, control1: c1, control2: c2)
            case "Q":
                let c1 = CGPoint(x: num(), y: num())
                cur = CGPoint(x: num(), y: num()); path.addQuadCurve(to: cur, control: c1)
            case "A":
                let rx = num(), ry = num(); _ = num()
                let large = num() != 0, sweep = num() != 0
                let end = CGPoint(x: num(), y: num())
                arc(&path, from: cur, to: end, r: min(rx, ry), large: large, sweep: sweep)
                cur = end
            default: i += 1
            }
        }
        return path
    }

    /// A circular SVG arc, from its endpoints to a centre and two angles.
    private static func arc(_ path: inout Path, from p0: CGPoint, to p1: CGPoint, r: CGFloat, large: Bool, sweep: Bool) {
        let mid = CGPoint(x: (p0.x + p1.x) / 2, y: (p0.y + p1.y) / 2)
        let dx = p1.x - p0.x, dy = p1.y - p0.y
        let chord = sqrt(dx * dx + dy * dy)
        let radius = max(r, chord / 2)
        let h = sqrt(max(radius * radius - chord * chord / 4, 0))
        // Unit normal to the chord; pick the side by the two flags.
        var nx = -dy / chord, ny = dx / chord
        if large == sweep { nx = -nx; ny = -ny }
        let center = CGPoint(x: mid.x + nx * h, y: mid.y + ny * h)
        let a0 = atan2(p0.y - center.y, p0.x - center.x)
        let a1 = atan2(p1.y - center.y, p1.x - center.x)
        // SVG sweep 1 = increasing angle in y-down space = clockwise on screen.
        path.addArc(center: center, radius: radius, startAngle: .radians(Double(a0)), endAngle: .radians(Double(a1)), clockwise: !sweep)
    }
}

extension EnvironmentValues {
    /// Shapes and the splash show their final frame, with no motion: the
    /// app-switcher cover.
    @Entry var holdStill = false
}

/// What's drawn on a pinned chat's card.
enum CardIcon: Hashable {
    case drawing(ShapeKind)
    case emoji(String)

    /// What was picked for a chat. Nil when nothing was, or when it's a
    /// drawing from a newer version of the app that we don't have.
    init?(picked: String?) {
        guard let picked else { return nil }
        if let kind = ShapeKind(rawValue: picked) {
            self = .drawing(kind)
        } else if picked.contains(where: { !$0.isASCII }) {
            self = .emoji(picked)
        } else {
            return nil
        }
    }
}

/// The colours to pick from for a pinned chat's card: all light, as the words
/// on it are dark. The core keeps the name.
enum CardColour: String, CaseIterable {
    case marigold, peach, coral, rose, lilac, blue, teal, green, lime, sand, graphite

    var title: String { rawValue.capitalized }

    var rgb: UInt32 {
        switch self {
        case .marigold: 0xFFD23F
        case .peach: 0xFFB48A
        case .coral: 0xFF8F80
        case .rose: 0xF4A6D0
        case .lilac: 0xC9BDFF
        case .blue: 0xB9D3FF
        case .teal: 0x86DCD2
        case .green: 0x5DC584
        case .lime: 0xCBE86B
        case .sand: 0xEBDDC3
        case .graphite: 0xD9DCE2
        }
    }
}

/// A `CardIcon` as a sticker: an emoji pops in and moves like our drawings.
struct CardSticker: View {
    let icon: CardIcon
    var size: CGFloat = 58
    var delay: Double = 0
    var phase: Double = 0

    var body: some View {
        switch icon {
        case .drawing(let kind): ShapeSticker(kind: kind, size: size, delay: delay, phase: phase)
        case .emoji(let emoji): EmojiSticker(emoji: emoji, size: size, delay: delay, phase: phase)
        }
    }
}

private struct EmojiSticker: View {
    let emoji: String
    let size: CGFloat
    let delay: Double
    let phase: Double

    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion
    @Environment(\.holdStill) private var holdStill
    @State private var shown = false
    private var still: Bool { systemReduceMotion || holdStill }

    var body: some View {
        Group {
            if still {
                art
            } else {
                TimelineView(.animation) { context in
                    let t = context.date.timeIntervalSinceReferenceDate + phase
                    art
                        .rotationEffect(.degrees(6 * sin(2 * .pi * t / 5.2)), anchor: .bottom)
                        .offset(y: -3 * abs(sin(.pi * t / 3.8)) * size / 58)
                }
            }
        }
        .scaleEffect(shown || still ? 1 : 0.01, anchor: UnitPoint(x: 0.5, y: 0.6))
        .offset(y: shown || still ? 0 : 18)
        .opacity(shown || still ? 1 : 0)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onAppear {
            guard !shown else { return }
            withAnimation(.spring(response: 0.55, dampingFraction: 0.55).delay(delay)) { shown = true }
        }
    }

    private var art: some View {
        Text(emoji)
            .font(.system(size: size * 0.8))
            .fixedSize()
            .frame(width: size, height: size)
    }
}
