import CoreText
import SwiftUI

// The app's type: Bricolage Grotesque for titles and names, TikTok Sans for
// what's read, and one word of Satisfy, a script, where a headline has
// something to be glad about. Screens take them from here and never name a font. The Android app has the same (Type.kt).
// What a font has no letters for, such as Hindi and emoji, the system draws
// in its own.

/// The bundled fonts, registered on first use.
enum Typeface {
    private static func register(_ file: String) -> Bool {
        guard let url = Bundle.main.url(forResource: file, withExtension: "ttf") else { return false }
        return CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
    }

    /// TikTok Sans (OFL): one variable font, asked for by the name of a
    /// weight. The system cuts it for the size it's read at.
    static let sans = register("TikTokSans")
    /// Satisfy (Apache 2.0). Only for `AccentHeadline`.
    static let script = register("Satisfy")

    #if os(iOS)
    /// The titles in Apple's own bars.
    @MainActor static func dressBars() {
        guard sans, let title = UIFont(name: name(.semibold), size: 17), let large = UIFont(name: name(.bold), size: 34) else { return }
        UINavigationBar.appearance().titleTextAttributes = [.font: title]
        UINavigationBar.appearance().largeTitleTextAttributes = [.font: large]
    }

    /// What's read, for one of UIKit's own text views.
    static func body() -> UIFont {
        let system = UIFont.preferredFont(forTextStyle: .body)
        guard sans, let font = UIFont(name: name(.regular), size: system.pointSize) else { return system }
        return font
    }
    #endif

    static func name(_ weight: Font.Weight) -> String {
        switch weight {
        case .ultraLight, .thin, .light, .regular: "TikTokSans-Regular"
        case .medium: "TikTokSans-Medium"
        case .semibold: "TikTokSans-SemiBold"
        case .bold: "TikTokSans-Bold"
        case .heavy: "TikTokSans-ExtraBold"
        default: "TikTokSans-Black"
        }
    }
}

/// The face of titles and names (OFL): one variable font, registered on first use.
private enum Bricolage {
    private static let registered: Bool = {
        guard let url = Bundle.main.url(forResource: "BricolageGrotesque", withExtension: "ttf") else { return false }
        var error: Unmanaged<CFError>?
        return CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) || error != nil
    }()
    nonisolated(unsafe) private static let base: CTFontDescriptor? = {
        guard registered,
              let url = Bundle.main.url(forResource: "BricolageGrotesque", withExtension: "ttf"),
              let all = CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor] else { return nil }
        return all.first
    }()
    nonisolated(unsafe) private static var cache: [String: CTFont] = [:]

    static func font(size: CGFloat, weight: CGFloat) -> CTFont? {
        let key = "\(size)-\(weight)"
        if let hit = cache[key] { return hit }
        guard let base else { return nil }
        // wght and opsz axes: 'wght' = 0x77676874, 'opsz' = 0x6F70737A.
        let variations: [NSNumber: NSNumber] = [0x7767_6874: NSNumber(value: Double(weight)), 0x6F70_737A: NSNumber(value: Double(min(max(size, 12), 96)))]
        let desc = CTFontDescriptorCreateCopyWithAttributes(base, [kCTFontVariationAttribute: variations] as CFDictionary)
        let font = CTFontCreateWithFontDescriptor(desc, size, nil)
        cache[key] = font
        return font
    }
}

extension Font {
    // SwiftUI's own names, for our font: a screen asks for `.system(size:)`
    // or `.body` as anywhere, and gets the app's. With a `design:`, as for
    // code and keys, it's still the system's.

    static func system(size: CGFloat) -> Font { system(size: size, weight: .regular) }

    static func system(size: CGFloat, weight: Font.Weight) -> Font {
        guard Typeface.sans else { return .system(size: size, weight: weight, design: .default) }
        return .custom(Typeface.name(weight), fixedSize: size)
    }

    // The sizes that follow the reader's text size, as large as Apple's.
    static var largeTitle: Font { scaled(34, .largeTitle) }
    static var title2: Font { scaled(22, .title2) }
    static var title3: Font { scaled(20, .title3) }
    static var headline: Font { scaled(17, .headline, .semibold) }
    static var body: Font { scaled(17, .body) }
    static var callout: Font { scaled(16, .callout) }
    static var subheadline: Font { scaled(15, .subheadline) }
    static var footnote: Font { scaled(13, .footnote) }
    static var caption: Font { scaled(12, .caption) }
    static var caption2: Font { scaled(11, .caption2) }

    private static func scaled(_ size: CGFloat, _ style: Font.TextStyle, _ weight: Font.Weight = .regular) -> Font {
        guard Typeface.sans else { return .system(style, design: .default, weight: weight) }
        #if os(macOS)
        let size = NSFont.preferredFont(forTextStyle: style.appKit).pointSize
        #endif
        return .custom(Typeface.name(weight), size: size, relativeTo: style)
    }

    /// Screen titles and names, with `displayTracking`: 600 for titles, 700
    /// for the big ones.
    static func display(_ size: CGFloat, weight: CGFloat = 600) -> Font {
        if let font = Bricolage.font(size: size, weight: weight) { return Font(font) }
        return system(size: size, weight: weight >= 700 ? .bold : .semibold)
    }

    fileprivate static func script(_ size: CGFloat) -> Font {
        guard Typeface.script else { return .system(size: size, weight: .bold) }
        return .custom("Satisfy-Regular", fixedSize: size)
    }
}

#if os(macOS)
private extension Font.TextStyle {
    var appKit: NSFont.TextStyle {
        switch self {
        case .largeTitle: .largeTitle
        case .title2: .title2
        case .title3: .title3
        case .headline: .headline
        case .callout: .callout
        case .subheadline: .subheadline
        case .footnote: .footnote
        case .caption: .caption1
        case .caption2: .caption2
        default: .body
        }
    }
}
#endif

extension View {
    /// For each window: what has no font of its own is in ours too.
    func appType() -> some View { font(.body) }

    /// Display type's tight tracking.
    func displayTracking(_ size: CGFloat) -> some View {
        tracking(-0.022 * size)
    }
}

/// A headline with one word of it, `accent`, in yellow script. For welcomes,
/// empty screens and good news only: never for messages, settings, buttons or
/// anything about security. Yellow alone can't be read on a light ground, so
/// there it has the stickers' black outline.
struct AccentHeadline: View {
    let text: String
    let accent: String
    var weight: CGFloat = 600
    var color = Palette.text
    /// Whether to outline it; left out, it is in light mode.
    var outlined: Bool?
    /// It grows with the reader's text size, though less than what's read.
    @ScaledMetric private var size: CGFloat
    @Environment(\.colorScheme) private var scheme

    init(_ text: String, accent: String, size: CGFloat, weight: CGFloat = 600, color: Color = Palette.text, outlined: Bool? = nil) {
        self.text = text
        self.accent = accent
        self.weight = weight
        self.color = color
        self.outlined = outlined
        _size = ScaledMetric(wrappedValue: size, relativeTo: .largeTitle)
    }

    var body: some View {
        ZStack {
            if outlined ?? (scheme == .light) {
                // SwiftUI has no outline for text: the word in black, a
                // little off to every side of the yellow one.
                ZStack {
                    ForEach(0 ..< 16, id: \.self) { i in
                        let angle = Double(i) / 16 * 2 * .pi
                        words(.clear, Palette.ink).offset(x: cos(angle) * size * 0.06, y: sin(angle) * size * 0.06)
                    }
                }
                .accessibilityHidden(true)
            }
            words(color, Palette.lemon)
        }
        #if os(iOS)
        // Not on a Mac, where this would make the window too tall.
        .fixedSize(horizontal: false, vertical: true)
        #endif
        // Room for the tails of the script's y and g.
        .padding(.bottom, size * 0.12)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .accessibilityAddTraits(.isHeader)
    }

    private func words(_ plain: Color, _ script: Color) -> Text {
        guard let at = text.range(of: accent) else { return sans(text, plain) }
        // The outline reaches into the spaces around it, so those are wider.
        let before = text[..<at.lowerBound], after = text[at.upperBound...]
        let gap = Text(" ").font(.display(size, weight: weight)).tracking(0.08 * size)
        let start = before.hasSuffix(" ") ? sans(String(before.dropLast()), plain) + gap : sans(String(before), plain)
        let end = after.hasPrefix(" ") ? gap + sans(String(after.dropFirst()), plain) : sans(String(after), plain)
        return start + Text(accent).font(.script(size * 1.14)).foregroundStyle(script) + end
    }

    private func sans(_ words: String, _ color: Color) -> Text {
        Text(words).font(.display(size, weight: weight)).tracking(-0.022 * size).foregroundStyle(color)
    }
}
