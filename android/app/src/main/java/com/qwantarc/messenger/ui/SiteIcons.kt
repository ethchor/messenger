package com.qwantarc.messenger.ui

import androidx.annotation.DrawableRes
import com.qwantarc.messenger.R
import com.qwantarc.messenger.core.LinkSite

/**
 * Each company's own icon, unchanged, to say where a link leads
 * (docs/SITE-ICONS.md says where they're from). Null for a site without one
 * here: a globe.
 */
@get:DrawableRes
internal val LinkSite.icon: Int?
    get() = when (this) {
        LinkSite.WEB -> null
        LinkSite.YOU_TUBE -> R.drawable.site_you_tube
        LinkSite.YOU_TUBE_MUSIC -> R.drawable.site_you_tube_music
        LinkSite.X -> R.drawable.site_x
        LinkSite.WHATS_APP -> R.drawable.site_whats_app
        LinkSite.INSTAGRAM -> R.drawable.site_instagram
        LinkSite.FACEBOOK -> R.drawable.site_facebook
        LinkSite.TIK_TOK -> R.drawable.site_tik_tok
        LinkSite.SPOTIFY -> R.drawable.site_spotify
        LinkSite.GIT_HUB -> R.drawable.site_git_hub
        LinkSite.REDDIT -> R.drawable.site_reddit
        LinkSite.LINKED_IN -> R.drawable.site_linked_in
        LinkSite.TELEGRAM -> R.drawable.site_telegram
        LinkSite.GOOGLE_MAPS -> R.drawable.site_google_maps
        LinkSite.APPLE_MAPS -> R.drawable.site_apple_maps
        LinkSite.DISCORD -> R.drawable.site_discord
        LinkSite.THREADS -> R.drawable.site_threads
        LinkSite.SNAPCHAT -> R.drawable.site_snapchat
        LinkSite.PINTEREST -> R.drawable.site_pinterest
        LinkSite.TWITCH -> R.drawable.site_twitch
        LinkSite.NETFLIX -> R.drawable.site_netflix
        LinkSite.PRIME_VIDEO -> R.drawable.site_prime_video
        LinkSite.HOTSTAR -> R.drawable.site_hotstar
        LinkSite.IMDB -> R.drawable.site_imdb
        LinkSite.AMAZON -> R.drawable.site_amazon
        LinkSite.FLIPKART -> R.drawable.site_flipkart
        LinkSite.ZOMATO -> R.drawable.site_zomato
        LinkSite.SWIGGY -> R.drawable.site_swiggy
        LinkSite.WIKIPEDIA -> R.drawable.site_wikipedia
        LinkSite.GOOGLE_DRIVE -> R.drawable.site_google_drive
        LinkSite.GOOGLE_DOCS -> R.drawable.site_google_docs
        LinkSite.GOOGLE_SHEETS -> R.drawable.site_google_sheets
        LinkSite.GOOGLE_SLIDES -> R.drawable.site_google_slides
        LinkSite.GOOGLE_FORMS -> R.drawable.site_google_forms
        LinkSite.GOOGLE_MEET -> R.drawable.site_google_meet
        LinkSite.ZOOM -> R.drawable.site_zoom
        LinkSite.TEAMS -> R.drawable.site_teams
        LinkSite.GOOGLE_PLAY -> R.drawable.site_google_play
        LinkSite.APP_STORE -> R.drawable.site_app_store
        LinkSite.APPLE_MUSIC -> R.drawable.site_apple_music
        LinkSite.SOUND_CLOUD -> R.drawable.site_sound_cloud
        LinkSite.MEDIUM -> R.drawable.site_medium
        LinkSite.QUORA -> R.drawable.site_quora
        LinkSite.STACK_OVERFLOW -> R.drawable.site_stack_overflow
    }
