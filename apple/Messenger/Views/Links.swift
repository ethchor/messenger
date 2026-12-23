import SwiftUI

// Links in a message. The core finds them in the text (links.rs): only http
// and https, and only where the text shows the address they go to. They open
// in the site's own app if it's here, or in the browser.

extension MessageView {
    /// Where the text's links go, in order.
    var links: [URL] {
        runs.compactMap { $0.link.flatMap { URL(string: $0) } }
    }
}

/// A message's text in its bubble, with links that open.
struct MessageWords: View {
    @Environment(\.openURL) private var openURL
    let message: MessageView
    /// The bubble's: a link is underlined, and as easy to read as the rest.
    let color: Color

    var body: some View {
        message.words
            .tint(color)
            .accessibilityLabel(message.spokenWords)
            .accessibilityActions {
                ForEach(Array(message.links.enumerated()), id: \.offset) { _, link in
                    Button("Open \(link.host() ?? "the link")") { openURL(link) }
                }
            }
    }
}
