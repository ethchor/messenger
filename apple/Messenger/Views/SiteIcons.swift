import SwiftUI

/// Each company's own icon, unchanged, to say where a link leads
/// (docs/SITE-ICONS.md says where they're from).
extension LinkSite {
    /// `nil` for a site without one here: a globe.
    var icon: ImageResource? {
        switch self {
        case .web: nil
        case .youTube: ImageResource.Sites.youTube
        case .youTubeMusic: ImageResource.Sites.youTubeMusic
        case .x: ImageResource.Sites.x
        case .whatsApp: ImageResource.Sites.whatsApp
        case .instagram: ImageResource.Sites.instagram
        case .facebook: ImageResource.Sites.facebook
        case .tikTok: ImageResource.Sites.tikTok
        case .spotify: ImageResource.Sites.spotify
        case .gitHub: ImageResource.Sites.gitHub
        case .reddit: ImageResource.Sites.reddit
        case .linkedIn: ImageResource.Sites.linkedIn
        case .telegram: ImageResource.Sites.telegram
        case .googleMaps: ImageResource.Sites.googleMaps
        case .appleMaps: ImageResource.Sites.appleMaps
        case .discord: ImageResource.Sites.discord
        case .threads: ImageResource.Sites.threads
        case .snapchat: ImageResource.Sites.snapchat
        case .pinterest: ImageResource.Sites.pinterest
        case .twitch: ImageResource.Sites.twitch
        case .netflix: ImageResource.Sites.netflix
        case .primeVideo: ImageResource.Sites.primeVideo
        case .hotstar: ImageResource.Sites.hotstar
        case .imdb: ImageResource.Sites.imdb
        case .amazon: ImageResource.Sites.amazon
        case .flipkart: ImageResource.Sites.flipkart
        case .zomato: ImageResource.Sites.zomato
        case .swiggy: ImageResource.Sites.swiggy
        case .wikipedia: ImageResource.Sites.wikipedia
        case .googleDrive: ImageResource.Sites.googleDrive
        case .googleDocs: ImageResource.Sites.googleDocs
        case .googleSheets: ImageResource.Sites.googleSheets
        case .googleSlides: ImageResource.Sites.googleSlides
        case .googleForms: ImageResource.Sites.googleForms
        case .googleMeet: ImageResource.Sites.googleMeet
        case .zoom: ImageResource.Sites.zoom
        case .teams: ImageResource.Sites.teams
        case .googlePlay: ImageResource.Sites.googlePlay
        case .appStore: ImageResource.Sites.appStore
        case .appleMusic: ImageResource.Sites.appleMusic
        case .soundCloud: ImageResource.Sites.soundCloud
        case .medium: ImageResource.Sites.medium
        case .quora: ImageResource.Sites.quora
        case .stackOverflow: ImageResource.Sites.stackOverflow
        }
    }
}
