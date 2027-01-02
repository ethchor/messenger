import CoreText
import SwiftUI

// The app's own type: Bricolage Grotesque for titles and names, and one word
// of Satisfy, a script, where a headline has something to be glad about.
// Screens take them from here and never name a font. What's read is in the
// system's own font. The Android app has the same (Type.kt).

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

/// Satisfy (Apache 2.0), registered on first use. Only for `AccentHeadline`.
private let hasScript: Bool = {
    guard let url = Bundle.main.url(forResource: "Satisfy", withExtension: "ttf") else { return false }
    return CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
}()

extension Font {
    /// Screen titles and names, with `displayTracking`: 600 for titles, 700
    /// for the big ones.
    static func display(_ size: CGFloat, weight: CGFloat = 600) -> Font {
        if let font = Bricolage.font(size: size, weight: weight) { return Font(font) }
        return .system(size: size, weight: weight >= 700 ? .bold : .semibold)
    }

    fileprivate static func script(_ size: CGFloat) -> Font {
        guard hasScript else { return .system(size: size, weight: .bold) }
        return .custom("Satisfy-Regular", fixedSize: size)
    }
}

extension View {
    /// Display type's tight tracking.
    func displayTracking(_ size: CGFloat) -> some View {
        tracking(-0.022 * size)
    }

    /// The system's font with its lines so far apart, and half of what that
    /// adds over the first and under the last: as the drawings have it.
    func lines(_ size: CGFloat, _ height: CGFloat) -> some View {
        let more = max(0, height - size * 1.193)
        return font(.system(size: size)).lineSpacing(more).padding(.vertical, more / 2)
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
