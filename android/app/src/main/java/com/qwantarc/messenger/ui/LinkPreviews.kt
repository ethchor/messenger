package com.qwantarc.messenger.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.imageResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.core.LinkDraft
import com.qwantarc.messenger.core.LinkPreview
import com.qwantarc.messenger.core.LinkSite
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.NewPreview
import com.qwantarc.messenger.core.linkFromAddress
import com.qwantarc.messenger.core.linkToPreview
import com.qwantarc.messenger.media.Pictures
import com.qwantarc.messenger.media.Preparation
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// What the links in messages lead to, for those who turned link previews on
// (previews.rs in the core): a card with what a page says, or a chip when
// there's only its address to go by. Whoever writes a link makes its card;
// nothing here contacts a site for a message that's only being read. The
// iPhone app has the same (LinkPreviews.swift).

// ---- in a message ----

/** Gets the preview of a message that came without one. */
internal val LocalFillPreview = staticCompositionLocalOf<(String, MessageView) -> Unit> { { _, _ -> } }

/** The picture that came with a message's link, by chat and message. */
internal val LocalPreviewPicture = staticCompositionLocalOf<suspend (String, String) -> ByteArray?> { { _, _ -> null } }

/** A site's own icon, or a globe. */
@Composable
internal fun SiteTile(site: LinkSite, size: Dp = 36.dp) {
    // The shape the icons are made for.
    val shape = RoundedCornerShape(size * 0.225f)
    // The line keeps a white icon apart from a light card, and a black one
    // from a dark bubble.
    val tile = Modifier.size(size).clip(shape).border(0.5.dp, Color.Gray.copy(alpha = 0.35f), shape)
    val icon = site.icon
    if (icon == null) {
        Globe(tile.background(Color(0xFFB9D3FF)))
    } else {
        val picture = ImageBitmap.imageResource(icon)
        // Smooth when it's drawn small.
        remember(picture) { picture.asAndroidBitmap().setHasMipMap(true) }
        Image(picture, contentDescription = null, modifier = tile, filterQuality = FilterQuality.Medium)
    }
}

@Composable
private fun Globe(modifier: Modifier) = Canvas(modifier) {
    val unit = size.width / 24f
    val line = Stroke(1.6f * unit)
    for (width in listOf(15.2f, 6.6f)) {
        drawOval(Palette.Ink, Offset((12f - width / 2) * unit, 4.4f * unit), Size(width * unit, 15.2f * unit), style = line)
    }
    for (y in listOf(9.6f, 14.4f)) {
        drawLine(Palette.Ink, Offset(4.7f * unit, y * unit), Offset(19.3f * unit, y * unit), 1.6f * unit, StrokeCap.Round)
    }
}

/**
 * What a message's link leads to, over its words. The bubble takes its taps,
 * like those on the links in the text ([PressedLink]).
 */
@Composable
internal fun LinkPreviewView(preview: LinkPreview, messageId: String, conversationId: String, color: Color, modifier: Modifier = Modifier) {
    Box(modifier.clip(RoundedCornerShape(16.dp)).background(color.copy(alpha = 0.08f))) {
        when {
            !preview.fromPage -> LinkChip(preview, color)
            preview.isWide && (preview.site == LinkSite.YOU_TUBE || preview.site == LinkSite.YOU_TUBE_MUSIC) ->
                VideoCard(preview, messageId, conversationId, color)
            else -> LinkCard(preview, messageId, conversationId, color)
        }
    }
}

private val LinkPreview.hasPicture: Boolean get() = width > 0u && height > 0u
private val LinkPreview.ratio: Float get() = if (hasPicture) width.toFloat() / height.toFloat() else 1f

/** Wide pictures go across the card; others are a square beside the words. */
private val LinkPreview.isWide: Boolean get() = hasPicture && ratio >= 1.2f && width >= 240u

/** A video: its picture with our play button, what it's called, and whose it is. */
@Composable
private fun VideoCard(preview: LinkPreview, messageId: String, conversationId: String, color: Color) {
    Column(Modifier.width(MediaWidth).padding(6.dp), verticalArrangement = Arrangement.spacedBy(9.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(11.dp)), contentAlignment = Alignment.Center) {
            PagePicture(messageId, conversationId, Modifier.matchParentSize())
            PlayButton()
        }
        Column(Modifier.padding(start = 5.dp, end = 5.dp, bottom = 4.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Words(preview.title, color, 15, lines = 2, FontWeight.SemiBold)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                SiteTile(preview.site, size = 18.dp)
                Words(preview.description.ifEmpty { preview.siteName }, color.copy(alpha = 0.8f), 12, lines = 1, FontWeight.Medium)
            }
        }
    }
}

@Composable
private fun LinkCard(preview: LinkPreview, messageId: String, conversationId: String, color: Color) {
    val wide = preview.isWide
    Column(Modifier.width(MediaWidth)) {
        if (wide) {
            PagePicture(messageId, conversationId, Modifier.fillMaxWidth().height(MediaWidth / preview.ratio.coerceAtMost(2.2f)))
        }
        Row(Modifier.padding(10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Row(
                    Modifier.padding(bottom = 1.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    SiteTile(preview.site, size = 18.dp)
                    Words(preview.siteName, color.copy(alpha = 0.75f), 12, lines = 1, FontWeight.SemiBold)
                }
                Words(preview.title, color, 15, lines = 2, FontWeight.SemiBold)
                if (preview.description.isNotEmpty()) {
                    // A post is what it says; a page is what it's called.
                    if (preview.site == LinkSite.X) {
                        Words(preview.description, color, 15, lines = 8)
                    } else {
                        Words(preview.description, color.copy(alpha = 0.8f), 13, lines = 3)
                    }
                }
            }
            if (preview.hasPicture && !wide) {
                PagePicture(messageId, conversationId, Modifier.size(60.dp).clip(RoundedCornerShape(11.dp)))
            }
        }
    }
}

@Composable
private fun LinkChip(preview: LinkPreview, color: Color) {
    Row(
        Modifier.width(MediaWidth).padding(start = 8.dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        SiteTile(preview.site)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Words(preview.title.ifEmpty { preview.siteName }, color, 15, lines = 2, FontWeight.SemiBold)
            if (preview.title.isNotEmpty()) Words(preview.siteName, color.copy(alpha = 0.75f), 12, lines = 1)
        }
        Icon(Glyphs.ArrowUpRight, contentDescription = null, tint = color.copy(alpha = 0.55f), modifier = Modifier.size(16.dp))
    }
}

@Composable
private fun Words(text: String, color: Color, size: Int, lines: Int, weight: FontWeight = FontWeight.Normal) = Text(
    text,
    color = color,
    fontSize = size.sp,
    lineHeight = (size * 1.33f).sp,
    fontWeight = weight,
    maxLines = lines,
    overflow = TextOverflow.Ellipsis,
)

/** On a video's picture. */
@Composable
private fun PlayButton() {
    Box(
        Modifier.shadow(5.dp, CircleShape).size(48.dp).background(Palette.Marigold, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        // A triangle's middle is left of where it looks to be.
        Icon(Glyphs.Play, contentDescription = null, tint = Palette.Ink, modifier = Modifier.offset(x = 1.dp).size(24.dp))
    }
}

/** The picture that came with a link, once it's decoded. */
@Composable
private fun PagePicture(messageId: String, conversationId: String, modifier: Modifier) {
    val fetch = LocalPreviewPicture.current
    var picture by remember(messageId) { mutableStateOf(Pictures.ofLink(messageId)) }
    LaunchedEffect(messageId) {
        if (picture == null) picture = fetch(conversationId, messageId)?.let { Pictures.ofLink(messageId, it) }
    }
    val shown = picture
    if (shown != null) {
        Image(shown.asImageBitmap(), contentDescription = null, contentScale = ContentScale.Crop, modifier = modifier)
    } else {
        Box(modifier.background(LocalContentColor.current.copy(alpha = 0.08f)))
    }
}

// ---- while writing ----

/**
 * The link being written, and what it leads to. It's read once it looks
 * finished, one at a time, and sending never waits for it.
 */
internal class LinkTyping(private val scope: CoroutineScope) {
    class Page(
        val preview: LinkPreview,
        /** What goes along: a small JPEG. */
        val picture: ByteArray?,
        val image: Bitmap?,
    )

    /** The link shown over the box, by its address alone while it's read. */
    var link by mutableStateOf<LinkPreview?>(null)
        private set
    var page by mutableStateOf<Page?>(null)
        private set

    /** The one in the text now, shown or not yet. */
    private var url: String? = null

    /** Sent without a preview: the writer closed it. */
    private val closed = mutableSetOf<String>()
    private var reading: Job? = null

    /** Without [read], a link that's new to the text isn't read. */
    fun textChanged(old: String, new: String, read: (suspend (String) -> LinkDraft?)?) {
        val next = linkToPreview(new)?.takeUnless { it in closed }
        if (next == url) return
        stop()
        if (next == null || read == null) return
        url = next
        // Pasted, or something was written after it: it's finished. Otherwise
        // more of it may be on the way.
        val finished = new.length - old.length > 1 || new.last().isWhitespace()
        reading = scope.launch {
            if (!finished) delay(800)
            link = linkFromAddress(next)
            val draft = read(next)?.takeIf { it.preview.fromPage }
            val picture = draft?.picture?.let { bytes ->
                withContext(Dispatchers.Default) { Preparation.linkPicture(bytes, withoutBars = draft.preview.site == LinkSite.YOU_TUBE) }
            }
            ensureActive()
            // A page that says nothing has nothing to send along.
            if (draft == null) link = null
            page = draft?.let { Page(it.preview, picture?.first, picture?.second) }
        }
    }

    /** The writer doesn't want it: this link goes without. */
    fun close() {
        url?.let { closed += it }
        stop()
    }

    /** What goes with the message, if it was read in time. */
    fun take(text: String): NewPreview? {
        val page = page?.takeIf { linkToPreview(text) == it.preview.url }
        clear()
        return page?.let { NewPreview(it.preview.url, it.preview.title, it.preview.description, it.picture) }
    }

    fun clear() {
        stop()
        closed.clear()
    }

    private fun stop() {
        reading?.cancel()
        reading = null
        url = null
        link = null
        page = null
    }
}

@Composable
internal fun rememberLinkTyping(): LinkTyping {
    val scope = rememberCoroutineScope()
    return remember { LinkTyping(scope) }
}

/** Over the box while a link is written: what will go along with it. */
@Composable
internal fun LinkTypingBar(typing: LinkTyping) {
    val page = typing.page
    val link = page?.preview ?: typing.link ?: return
    Row(
        Modifier
            .padding(start = 10.dp, end = 10.dp, top = 6.dp)
            .fillMaxWidth()
            .background(incomingBubble(isDark()), RoundedCornerShape(18.dp))
            .padding(start = 12.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        val image = page?.image
        if (image != null) {
            Image(
                image.asImageBitmap(),
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.size(44.dp).clip(RoundedCornerShape(11.dp)),
            )
        } else {
            SiteTile(link.site)
        }
        Column(Modifier.weight(1f)) {
            Text(
                if (page == null) "Reading the link…" else link.title,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                link.siteName,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (page == null) CircularProgressIndicator(Modifier.size(18.dp), color = MaterialTheme.colorScheme.onSurfaceVariant, strokeWidth = 2.dp)
        IconButton(onClick = typing::close) { Icon(Glyphs.Close, contentDescription = "Send without a preview") }
    }
}
