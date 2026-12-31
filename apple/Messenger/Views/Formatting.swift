import SwiftUI

// How a message's text is drawn: bold, italic, struck out and code, quotes
// and lists, with its mentions and links. The core takes the text apart
// (formatting.rs), so every device draws the same; these views only draw what
// it says. The Android app has the same (Formatting.kt).

/// The parts of a message's text, one below the other.
struct MessageParts: View {
    @Environment(AppModel.self) private var model
    /// Drawn as it is where there are no parts.
    let text: String
    let blocks: [TextBlock]
    /// The bubble's: the bar beside a quote and the ground under code are a
    /// lighter shade of it.
    let color: Color
    let font: Font
    /// How far in each list in a list goes.
    @ScaledMetric(relativeTo: .body) private var step: CGFloat = 16

    var body: some View {
        if blocks.isEmpty {
            Text(text)
        } else {
            VStack(alignment: .leading, spacing: 3) {
                ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                    part(block).padding(.top, block.gap ? 8 : 0)
                }
            }
        }
    }

    @ViewBuilder
    private func part(_ block: TextBlock) -> some View {
        let words = block.text(model, font: font, color: color)
        switch block.kind {
        case .text:
            words
        case .quote:
            words
                .padding(.leading, 10)
                .overlay(alignment: .leading) {
                    Capsule().fill(color.opacity(0.5)).frame(width: 3)
                }
        case .item:
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                // As wide as the widest, so "9." stands above "10.".
                ZStack(alignment: .trailing) {
                    Text(widestMarker).hidden()
                    Text(block.marker)
                }
                .monospacedDigit()
                words
            }
            .padding(.leading, CGFloat(block.indent) * step)
        case .code:
            words
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(color.opacity(0.1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
    }

    private var widestMarker: String {
        blocks.map(\.marker).max { $0.count < $1.count } ?? ""
    }
}

@MainActor
extension TextBlock {
    /// What it says: mentions bold and by the name we know the person by,
    /// what's for us bolder and on marigold, links underlined.
    fileprivate func words(_ model: AppModel, font: Font, color: Color, opensLinks: Bool = true) -> AttributedString {
        var whole = AttributedString()
        for run in runs {
            var piece = AttributedString(run.mention.map { "@\(model.name($0))" } ?? run.text)
            var look: Font?
            if run.code { look = font.monospaced() }
            if run.forUs {
                look = (look ?? font).weight(.heavy)
                piece.foregroundColor = Palette.ink
                piece.backgroundColor = Palette.marigold
            } else {
                if run.bold {
                    look = (look ?? font).bold()
                } else if run.mention != nil {
                    look = (look ?? font).weight(.semibold)
                }
                // A block of code has its own ground.
                if run.code && kind != .code { piece.backgroundColor = color.opacity(0.12) }
            }
            if run.italic { look = (look ?? font).italic() }
            if let look { piece.font = look }
            if run.strike { piece.strikethroughStyle = .single }
            if let link = run.link {
                piece.underlineStyle = .single
                if opensLinks { piece.link = URL(string: link) }
            }
            // No language: the system would hyphenate a long address or a
            // command, and the hyphen looks like part of it.
            if run.link != nil || run.code { piece.languageIdentifier = "zxx" }
            whole.append(piece)
        }
        return whole
    }

    /// The same as `words`, as text that knows where its links are (see
    /// `HoldsLinks`).
    fileprivate func text(_ model: AppModel, font: Font, color: Color) -> Text {
        let words = words(model, font: font, color: color)
        guard #available(iOS 18, macOS 15, *), runs.contains(where: { $0.link != nil }) else { return Text(words) }
        return words.runs[\.link].reduce(Text(verbatim: "")) { whole, run in
            let piece = Text(AttributedString(words[run.1]))
            return whole + (run.0.map { piece.customAttribute(LinkPlace(url: $0)) } ?? piece)
        }
    }
}

#if os(iOS)
extension MessageView {
    /// The text to choose a part of, looking as it does in the bubble.
    @MainActor
    func selectable(_ model: AppModel, color: UIColor) -> NSAttributedString {
        let body = UIFont.preferredFont(forTextStyle: .body)
        let plain: [NSAttributedString.Key: Any] = [.font: body, .foregroundColor: color]
        guard !blocks.isEmpty else { return NSAttributedString(string: text, attributes: plain) }
        let whole = NSMutableAttributedString()
        for (i, block) in blocks.enumerated() {
            if i > 0 { whole.append(NSAttributedString(string: block.gap ? "\n\n" : "\n", attributes: plain)) }
            if !block.marker.isEmpty {
                let marker = String(repeating: "    ", count: Int(block.indent)) + block.marker + " "
                whole.append(NSAttributedString(string: marker, attributes: plain))
            }
            for run in block.runs {
                var look = plain
                var font = run.code ? UIFont.monospacedSystemFont(ofSize: body.pointSize, weight: .regular) : body
                var traits = font.fontDescriptor.symbolicTraits
                if run.bold || run.mention != nil { traits.insert(.traitBold) }
                if run.italic { traits.insert(.traitItalic) }
                if let descriptor = font.fontDescriptor.withSymbolicTraits(traits) { font = UIFont(descriptor: descriptor, size: 0) }
                look[.font] = font
                if run.strike { look[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
                if run.link != nil { look[.underlineStyle] = NSUnderlineStyle.single.rawValue }
                whole.append(NSAttributedString(string: run.mention.map { "@\(model.name($0))" } ?? run.text, attributes: look))
            }
        }
        return whole
    }
}

/// A message's words with the system's own handles, all of them chosen at
/// first, and its menu: Copy, Look Up, Translate.
struct SelectableWords: UIViewRepresentable {
    let text: NSAttributedString
    let tint: UIColor

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.backgroundColor = .clear
        view.textContainerInset = .zero
        view.textContainer.lineFragmentPadding = 0
        view.attributedText = text
        view.tintColor = tint
        view.alwaysBounceVertical = false
        let menu = UIEditMenuInteraction(delegate: context.coordinator)
        view.addInteraction(menu)
        Task { @MainActor in
            // Once it's in the window: nothing can be chosen before that.
            for _ in 0..<20 where view.window == nil { try? await Task.sleep(for: .milliseconds(20)) }
            view.becomeFirstResponder()
            view.selectAll(nil)
            // The menu comes by itself only after a touch.
            try? await Task.sleep(for: .milliseconds(250))
            guard view.window != nil else { return }
            let over = UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: view.bounds.midX, y: 0))
            over.preferredArrowDirection = .down
            menu.presentEditMenu(with: over)
        }
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {}

    func makeCoordinator() -> MenuPlace { MenuPlace() }

    /// Keeps the menu off the words.
    final class MenuPlace: NSObject, UIEditMenuInteractionDelegate {
        func editMenuInteraction(_ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration) -> CGRect {
            interaction.view?.bounds.insetBy(dx: 0, dy: -10) ?? .null
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        let width = min(proposal.width ?? 276, 276)
        let whole = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        // A long one scrolls.
        return CGSize(width: min(whole.width, width), height: min(whole.height, 380))
    }
}
#endif

@MainActor
extension MessageView {
    /// The text in one piece, for where there's no room for its parts. Its
    /// links don't open.
    func words(_ model: AppModel, font: Font, color: Color) -> Text {
        guard !blocks.isEmpty else { return Text(text) }
        var whole = AttributedString()
        for (i, block) in blocks.enumerated() {
            if i > 0 { whole.append(AttributedString(block.gap ? "\n\n" : "\n")) }
            if !block.marker.isEmpty {
                whole.append(AttributedString(String(repeating: "    ", count: Int(block.indent)) + block.marker + " "))
            }
            whole.append(block.words(model, font: font, color: color, opensLinks: false))
        }
        return Text(whole)
    }
}

@MainActor
extension [TextBlock] {
    /// The text as it's read out: a mention is the person's name, a link the
    /// site it goes to, and what only shows is said.
    func spoken(_ model: AppModel) -> String {
        map { block in
            let says = block.runs.map { run in
                if let site = run.link.flatMap({ URL(string: $0)?.host() }) { return "link to \(site)" }
                let words = run.mention.map { model.name($0) } ?? run.text
                return run.strike ? "\(words), crossed out," : words
            }.joined()
            switch block.kind {
            case .text: return says
            case .quote: return "Quote: \(says)"
            case .item: return block.marker == "•" ? says : "\(block.marker) \(says)"
            case .code: return "Code: \(says)"
            }
        }.joined(separator: "\n")
    }
}

extension MessageView {
    /// The text without its marks, for where it's shown in short.
    var textInShort: String {
        guard !blocks.isEmpty else { return text }
        return blocks.map { block in
            (block.marker.isEmpty ? "" : block.marker + " ") + block.runs.map(\.text).joined()
        }.joined(separator: "\n")
    }
}
