package com.qwantarc.messenger

import kotlinx.coroutines.flow.MutableStateFlow

/** Whether there's something of the app to see. The activity keeps it current; services read it. */
object AppVisibility {
    /** The app itself is on screen. */
    val onScreen = MutableStateFlow(false)

    /** It isn't, but its call is, in the system's own small window over other apps. */
    val floating = MutableStateFlow(false)

    /** It isn't, but its call is, over the phone's lock screen. */
    val overLock = MutableStateFlow(false)
}
