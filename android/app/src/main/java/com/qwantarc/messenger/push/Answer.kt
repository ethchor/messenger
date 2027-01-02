package com.qwantarc.messenger.push

/** What someone has said about notifications so far, and what this phone has to deliver them. */
internal data class Answer(
    /** Their switch; null before they've said anything. */
    val enabled: Boolean? = null,
    /** They turned them down themselves: "Not now" on the page that asks, or the switch in Settings. */
    val saidNo: Boolean = false,
    /** Whether their yes was to Google delivering; null while there was no yes, or only one that couldn't say. */
    val toGoogle: Boolean? = null,
    /** A service delivers already. */
    val hasService: Boolean = false,
    /** Google's service is on this phone. */
    val hasGoogle: Boolean = true,
) {
    /** There's nothing to ask: they said no, or yes to what there is on this phone. */
    val isFinal: Boolean
        get() = when {
            hasService -> true
            enabled == null -> false
            // Up to version 499690, leaving the page with Back was kept as a no, and so was Android's own no after
            // their yes. Neither can be told from "Not now" any more, so whoever has such a no is asked once more.
            // One that came after a yes is from the switch in Settings, and counts.
            !enabled -> saidNo || toGoogle != null
            else -> toGoogle == true || !hasGoogle
        }
}

/** What came of Android's own question. */
internal enum class AndroidSaid {
    Yes,

    /** They told Android no. */
    No,

    /** They went back, and told it nothing. */
    Nothing,

    /** It said no by itself. After two of theirs it no longer asks, and only its settings help. */
    NoByItself;

    companion object {
        /** Much more than Android takes to say no by itself, and less than anyone takes to read its question and go back. */
        private const val BY_ITSELF_MS = 1_000L

        /**
         * All an app learns from Android is whether it's [allowed], and whether it was told no exactly once
         * ([onceBefore], [onceAfter]). Any no of theirs changes that. If nothing changed, it's the time that tells
         * whether they saw a question. [againNothing] is for a phone so slow that it doesn't: the second time, the
         * button has to lead somewhere.
         */
        fun of(allowed: Boolean, onceBefore: Boolean, onceAfter: Boolean, tookMs: Long, againNothing: Boolean): AndroidSaid = when {
            allowed -> Yes
            onceBefore != onceAfter -> No
            tookMs > BY_ITSELF_MS && !againNothing -> Nothing
            else -> NoByItself
        }
    }
}
