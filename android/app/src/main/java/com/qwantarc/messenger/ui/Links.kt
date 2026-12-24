package com.qwantarc.messenger.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import com.qwantarc.messenger.core.MessageView

// Links in a message. The core finds them in the text (links.rs): only http
// and https, and only where the text shows the address they go to. They open
// in the site's own app if it's here, or in the browser. The iPhone app has
// the same (Links.swift).

/** Marks where a link is in a message's text; the annotation's item is where it goes. */
internal const val LINK = "link"

/** Where the text's links go, in order. */
internal val MessageView.links: List<String>
    get() = blocks.flatMap { it.runs }.mapNotNull { it.link }

/** The site a link goes to: "youtube.com". */
internal fun siteOf(link: String): String = Uri.parse(link).host ?: link

/** The pages a server has about itself, for [serverPage]. */
internal const val TERMS = "terms"
internal const val PRIVACY_POLICY = "privacy"

internal fun serverPage(server: String, page: String): String = server.trim().trimEnd('/') + "/" + page

/** Opens it at once: links in messages go through [LocalOpenLink], which asks first. */
internal fun openLink(context: Context, link: String) {
    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(link)).addCategory(Intent.CATEGORY_BROWSABLE)
    if (runCatching { context.startActivity(intent) }.isFailure) {
        Toast.makeText(context, "No app here can open this link.", Toast.LENGTH_SHORT).show()
    }
}

/**
 * The link under the finger, in a message's bubble. The bubble takes the tap
 * itself, so on a link too, holding opens the message's menu and a double
 * tap gives a heart.
 */
internal class PressedLink {
    var link: String? = null
        private set

    /** For the bubble, around the text: a new touch, on no link so far. */
    fun Modifier.forgetsLink(): Modifier = pointerInput(Unit) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            link = null
        }
    }

    /** For a card or a chip that stands for a link. */
    fun Modifier.isLink(to: String): Modifier = pointerInput(to) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            link = to
        }
    }

    /** For each part of the text itself, laid out as [layout] says. */
    fun Modifier.findsLink(layout: () -> TextLayoutResult?): Modifier = pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            link = layout()?.linkAt(down.position)
        }
    }
}

private fun TextLayoutResult.linkAt(position: Offset): String? {
    val text = layoutInput.text
    if (text.isEmpty() || position.y > size.height) return null
    val line = getLineForVerticalPosition(position.y)
    if (position.x < getLineLeft(line) || position.x > getLineRight(line)) return null
    // The nearest gap between two characters may be the one behind the finger's.
    val gap = getOffsetForPosition(position).coerceIn(0, text.length - 1)
    val at = if (gap > 0 && position.x < getBoundingBox(gap).left) gap - 1 else gap
    return text.getStringAnnotations(LINK, at, at + 1).firstOrNull()?.item
}

/** For TalkBack: opens a message's links from its actions. */
internal fun Modifier.linkActions(message: MessageView, open: (String) -> Unit): Modifier {
    val links = message.links
    if (links.isEmpty()) return this
    return semantics {
        customActions = links.map { link ->
            CustomAccessibilityAction("Open ${siteOf(link)}") { open(link); true }
        }
    }
}
