# Site icons

Links to popular sites show the company's own icon (`sites.rs` decides which site an address belongs to). Any other site gets a globe.

- The icons are the ones the companies publish. We don't draw or change them, only make them smaller. They were taken on 23 December 2026.
- They only say where a link leads. They belong to their companies, and this repository's authors claim no rights in them.
- Both apps have the same pictures, 168 pixels wide: `apple/Messenger/Assets.xcassets/Sites` and `android/app/src/main/res/drawable-nodpi/site_*.png`.

| Taken from | Icons |
|---|---|
| The company's app on the App Store (Apple's lookup, `itunes.apple.com/lookup?id=…`, says who published it) | all but the ones below |
| The company's app on Google Play | Amazon, Zomato (the App Store had their Christmas icons) |
| The company's site | Snapchat, App Store, Stack Overflow |
| Google's own marks, on white: `workspace.google.com`, `play.google.com` | Google Forms, Google Play |

When a company changes its icon, replace both pictures. To add a site: a `Site` in `sites.rs` and in the FFI, the two pictures, and a line in `SiteIcons.swift` and `SiteIcons.kt`; neither app builds without its line.
