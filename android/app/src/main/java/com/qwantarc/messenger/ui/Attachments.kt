package com.qwantarc.messenger.ui

import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.sp
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.text.format.Formatter
import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import com.qwantarc.messenger.AttachmentRef
import com.qwantarc.messenger.core.AttachmentKind
import com.qwantarc.messenger.core.AttachmentState
import com.qwantarc.messenger.core.AttachmentView
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.media.MediaFiles
import com.qwantarc.messenger.media.Pictures
import com.qwantarc.messenger.media.VoicePlayer

/** How wide a message's photos and videos are. */
internal val MediaWidth = 240.dp

/** The bubble's column for text and other files; the grid reaches 9 dp past it on either side, nearly to the bubble's edge. */
internal val AttachmentColumnWidth = MediaWidth - 18.dp

internal val AttachmentView.isVisual: Boolean
    get() = kind == AttachmentKind.PHOTO || kind == AttachmentKind.VIDEO

/** Here to show or play: ours, or theirs once fetched. */
internal val AttachmentView.localPath: String?
    get() = if (state == AttachmentState.READY || state == AttachmentState.UPLOADING) path else null

/** The text, or what was sent when there's none: "Photo", "Voice message"… (the core's words in the chat list). */
internal val MessageView.previewText: String
    get() {
        val first = attachments.firstOrNull()
        if (text.isNotEmpty() || first == null) return textInShort
        val n = attachments.size
        if (attachments.any { it.kind != first.kind }) return "$n attachments"
        return when (first.kind) {
            AttachmentKind.PHOTO -> if (n == 1) "Photo" else "$n photos"
            AttachmentKind.VIDEO -> if (n == 1) "Video" else "$n videos"
            AttachmentKind.VOICE -> if (n == 1) "Voice message" else "$n voice messages"
            AttachmentKind.FILE -> if (n == 1) first.fileName.ifEmpty { "File" } else "$n files"
        }
    }

/** "0:42", or "1:02:03" for the long ones. */
internal fun durationText(milliseconds: Long): String {
    val total = ((milliseconds + 500) / 1000).coerceAtLeast(0)
    val (hours, minutes, seconds) = Triple(total / 3600, total / 60 % 60, total % 60)
    return if (hours > 0) "%d:%02d:%02d".format(hours, minutes, seconds) else "%d:%02d".format(minutes, seconds)
}

internal fun sizeText(context: Context, bytes: ULong): String =
    Formatter.formatShortFileSize(context, bytes.toLong().coerceAtLeast(0))

/** Opens a file in another app, under the name it was sent with. False if none can. */
internal fun openFile(context: Context, attachment: AttachmentView, path: String): Boolean {
    val uri = MediaFiles.shareable(context, path, attachment.fileName)
    val intent = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, attachment.contentType)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    return try {
        context.startActivity(intent)
        true
    } catch (e: ActivityNotFoundException) {
        false
    }
}

/** Photos and videos open in the viewer; other files in another app. */
internal fun openAttachment(
    context: Context,
    attachment: AttachmentView,
    message: MessageView,
    conversationId: String,
    view: (MediaSelection) -> Unit,
) {
    val path = attachment.localPath ?: return
    if (attachment.isVisual) {
        view(MediaSelection(conversationId, message.id, attachment.position))
    } else if (!openFile(context, attachment, path)) {
        Toast.makeText(context, "No app here can open this file.", Toast.LENGTH_SHORT).show()
    }
}

/** Shares a file with another app, under the name it was sent with. */
internal fun shareFile(context: Context, attachment: AttachmentView, path: String) {
    val uri = MediaFiles.shareable(context, path, attachment.fileName)
    val intent = Intent(Intent.ACTION_SEND)
        .setType(attachment.contentType)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    intent.clipData = ClipData.newRawUri(null, uri)
    context.startActivity(Intent.createChooser(intent, null))
}

// ---- photos and videos ----

/**
 * A message's photos and videos: one large; two side by side; three or more
 * in two columns, with "+N" on the fourth when there are more.
 */
@Composable
internal fun MediaGrid(
    items: List<AttachmentView>,
    conversationId: String,
    messageId: String,
    fetching: Set<AttachmentRef>,
    onOpen: (AttachmentView) -> Unit,
    onDownload: (AttachmentRef) -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val gap = 2.dp
    val half = (MediaWidth - gap) / 2

    @Composable
    fun tile(index: Int, width: Dp, height: Dp, more: Int = 0) {
        val item = items[index]
        val ref = AttachmentRef(conversationId, messageId, item.position)
        MediaTile(
            attachment = item,
            ref = ref,
            fetching = ref in fetching,
            more = more,
            onOpen = { onOpen(item) },
            onDownload = { onDownload(ref) },
            onLongPress = onLongPress,
            modifier = Modifier.size(width, height),
        )
    }

    if (items.size >= 2) {
        // Two or more sent together: an album, a stack of cards.
        AlbumStack(items, conversationId, messageId, fetching, onOpen, onDownload, onLongPress, modifier)
        return
    }
    Column(modifier.width(MediaWidth).clip(RoundedCornerShape(PictureCorner)), verticalArrangement = Arrangement.spacedBy(gap)) {
        if (items.size == 1) tile(0, MediaWidth, singleHeight(items[0]))
    }
}

internal val PictureCorner = 14.dp
private val CardCorner = 22.dp
private val CardWidth = 214.dp
private val CardHeight = 262.dp
/** How far each card behind peeks over the one before it. */
private val CardPeek = 14.dp
/** The top one rises a little when it's pulled aside. */
private val CardRise = 10.dp
/** Between an album's cards and what was written with them. */
internal val AlbumGap = 16.dp

private fun albumHeight(count: Int) = CardHeight + CardPeek * minOf(count - 1, 2) + CardRise

/** An album's cards, with what peeks over them: at the top of their message, on its side of the chat. */
internal fun albumOutline(count: Int, outgoing: Boolean) = MessageOutline(RoundedCornerShape(CardCorner)) {
    val wide = CardWidth.toPx()
    Rect(Offset(if (isAtRight(outgoing, layoutDirection)) size.width - wide else 0f, CardRise.toPx()), Size(wide, (albumHeight(count) - CardRise).toPx()))
}

/** What was written with it, which is this large, below it and on the same side. */
internal fun albumWordsOutline(shape: RoundedCornerShape, words: () -> IntSize, outgoing: Boolean) = MessageOutline(shape) {
    val of = words().toSize()
    Rect(Offset(if (isAtRight(outgoing, layoutDirection)) size.width - of.width else 0f, size.height - of.height), of)
}

private fun isAtRight(outgoing: Boolean, direction: LayoutDirection) = outgoing == (direction == LayoutDirection.Ltr)

/**
 * On a bubble: an arrow from what was written with an album up to its cards,
 * as if drawn by hand. Beside a few words it goes up under the cards; with
 * more it goes round their side, from beside the bubble or from the top of a
 * wide one. It's drawn past the bubble's own bounds.
 */
internal fun Modifier.albumArrow(outgoing: Boolean, color: Color) = drawWithCache {
    val width = size.width / density
    val cards = CardWidth.value
    val middle = minOf(size.height / density * 0.58f, 31f)
    val atRight = isAtRight(outgoing, layoutDirection)
    // From the edge that the cards and the bubble share, and from the bubble's top.
    fun x(from: Float) = if (atRight) size.width - from * density else from * density
    fun y(from: Float) = from * density
    val path = Path()
    fun curve(x1: Float, y1: Float, x2: Float, y2: Float, x3: Float, y3: Float) = path.cubicTo(x(x1), y(y1), x(x2), y(y2), x(x3), y(y3))
    fun head(x1: Float, y1: Float, x2: Float, y2: Float, x3: Float, y3: Float) {
        path.moveTo(x(x1), y(y1))
        path.lineTo(x(x2), y(y2))
        path.lineTo(x(x3), y(y3))
    }
    if (width <= cards - 84) {
        val foot = width + 20
        val tip = minOf(width + 72, cards - 26)
        val run = tip - foot
        path.moveTo(x(foot), y(middle))
        curve(foot + 0.65f * run, middle + 3, foot + 1.04f * run, middle - 11, tip, -5f)
        head(tip + 9, 3f, tip, -7f, tip - 10, 2f)
    } else {
        val side: Float
        if (width < cards + 36) {
            side = -48f
            val foot = width + 12
            path.moveTo(x(foot), y(middle))
            curve(foot + maxOf(20f, (cards + 36 - width) / 2), middle + 4, maxOf(cards + 52, width + 34), side + 4, cards + 12, side)
        } else {
            side = -62f
            path.moveTo(x(cards + 32), y(-8f))
            curve(cards + 42, -36f, cards + 36, side + 4, cards + 12, side)
        }
        head(cards + 20, side - 10, cards + 9, side, cards + 20, side + 9)
    }
    val line = Stroke(3.2f * density, cap = StrokeCap.Round, join = StrokeJoin.Round)
    onDrawBehind { drawPath(path, color, style = line) }
}

/**
 * An album, as designed: upright cards stacked, the next two peeking above
 * (each 14 dp higher, 6% smaller and darker). Swipe past 50 dp to flip; tap
 * the top card to open it.
 */
@Composable
private fun AlbumStack(
    items: List<AttachmentView>,
    conversationId: String,
    messageId: String,
    fetching: Set<AttachmentRef>,
    onOpen: (AttachmentView) -> Unit,
    onDownload: (AttachmentRef) -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier,
) {
    val count = items.size
    var top by remember { mutableStateOf(0) }
    val drag = remember { androidx.compose.animation.core.Animatable(0f) }
    val scope = rememberCoroutineScope()
    val flip = androidx.compose.animation.core.tween<Float>(420, easing = androidx.compose.animation.core.CubicBezierEasing(0.3f, 1.3f, 0.5f, 1f))
    val density = androidx.compose.ui.platform.LocalDensity.current
    val threshold = with(density) { 50.dp.toPx() }
    Box(
        modifier.size(CardWidth, albumHeight(count))
            .pointerInput(count) {
                detectHorizontalDragGestures(
                    onDragEnd = {
                        val dx = drag.value
                        if (dx < -threshold) top = (top + 1) % count else if (dx > threshold) top = (top - 1 + count) % count
                        scope.launch { drag.snapTo(0f) }
                    },
                    onDragCancel = { scope.launch { drag.animateTo(0f, flip) } },
                ) { change, amount ->
                    change.consume()
                    scope.launch { drag.snapTo(drag.value + amount) }
                }
            }
            .semantics(mergeDescendants = false) {
                contentDescription = "Album, $count items. Showing ${top + 1}. Swipe to flip"
            },
        contentAlignment = Alignment.BottomCenter,
    ) {
        for (depth in 2 downTo 0) {
            if (depth >= count) continue
            val index = (top + depth) % count
            val item = items[index]
            val ref = AttachmentRef(conversationId, messageId, item.position)
            val isTop = depth == 0
            val lift by androidx.compose.animation.core.animateFloatAsState(depth.toFloat(), flip, label = "lift")
            androidx.compose.runtime.key(item.position) {
                Box(
                    Modifier.size(CardWidth, CardHeight)
                        .graphicsLayer {
                            val s = 1f - 0.06f * lift
                            scaleX = s; scaleY = s
                            transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0.5f, 0f)
                            translationY = if (isTop) -kotlin.math.abs(drag.value) * 0.06f else -CardPeek.toPx() * lift
                            translationX = if (isTop) drag.value else 0f
                            shadowElevation = 12.dp.toPx()
                            shape = RoundedCornerShape(CardCorner)
                            clip = true
                        },
                ) {
                    MediaTile(
                        attachment = item,
                        ref = ref,
                        fetching = ref in fetching,
                        more = 0,
                        onOpen = { if (isTop) onOpen(item) },
                        onDownload = { if (isTop) onDownload(ref) },
                        onLongPress = onLongPress,
                        modifier = Modifier.matchParentSize(),
                    )
                    if (!isTop) Box(Modifier.matchParentSize().background(Color.Black.copy(alpha = minOf(0.45f, 0.18f * depth))))
                    if (isTop) {
                        Text(
                            "${index + 1} / $count", fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Color.White,
                            modifier = Modifier.align(Alignment.TopEnd).padding(10.dp).background(Color.Black.copy(alpha = 0.5f), CircleShape)
                                .padding(horizontal = 9.dp, vertical = 4.dp),
                        )
                    }
                }
            }
        }
    }
}

/** Tall pictures stay taller than wide ones, within reason. */
private fun singleHeight(item: AttachmentView): Dp {
    if (item.width == 0u || item.height == 0u) return MediaWidth * 0.75f
    val ratio = item.height.toFloat() / item.width.toFloat()
    return MediaWidth * ratio.coerceIn(0.5f, 1.35f)
}

/**
 * One photo or video in a grid, with what's going on with it: on its way up
 * or down, waiting for a tap, or gone.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MediaTile(
    attachment: AttachmentView,
    ref: AttachmentRef,
    fetching: Boolean,
    more: Int,
    onOpen: () -> Unit,
    onDownload: () -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier,
) {
    val context = LocalContext.current
    val maxSide = with(LocalDensity.current) { MediaWidth.roundToPx() }
    val thumbnail = remember(ref, attachment.thumbnail) {
        attachment.thumbnail?.let { Pictures.thumbnail(it, "${ref.messageId}/${ref.position}") }
    }
    val what = if (attachment.kind == AttachmentKind.VIDEO) "Video" else "Photo"
    val description = when (attachment.state) {
        AttachmentState.REMOTE -> if (fetching) "$what, downloading" else "$what, ${sizeText(context, attachment.size)}, download"
        AttachmentState.FAILED -> "$what: ${attachment.error ?: "can't be fetched"}"
        AttachmentState.UPLOADING -> "$what, sending"
        AttachmentState.READY -> if (more > 0) "$what, and $more more" else what
    }
    Box(
        modifier
            .background(Color.Black.copy(alpha = 0.08f))
            .combinedClickable(
                onClick = {
                    when (attachment.state) {
                        AttachmentState.READY, AttachmentState.UPLOADING -> onOpen()
                        AttachmentState.REMOTE -> onDownload()
                        AttachmentState.FAILED -> Unit
                    }
                },
                onLongClick = onLongPress,
            )
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        val path = attachment.localPath
        when {
            path != null -> LocalPicture(path, attachment.kind == AttachmentKind.VIDEO, maxSide, thumbnail, Modifier.matchParentSize())
            thumbnail != null -> BlurredThumbnail(thumbnail, Modifier.matchParentSize())
        }
        val chip = Modifier.background(Color.Black.copy(alpha = 0.45f), CircleShape)
        when (attachment.state) {
            AttachmentState.REMOTE ->
                if (fetching) {
                    CircularProgressIndicator(chip.padding(8.dp).size(24.dp), color = Color.White, strokeWidth = 2.dp)
                } else {
                    Row(chip.padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Glyphs.Download, contentDescription = null, tint = Color.White, modifier = Modifier.size(16.dp))
                        Text(sizeText(context, attachment.size), color = Color.White, style = MaterialTheme.typography.labelSmall)
                    }
                }
            AttachmentState.FAILED -> Text(
                attachment.error ?: "This file can't be fetched.",
                color = Color.White,
                style = MaterialTheme.typography.labelSmall,
                modifier = Modifier.padding(8.dp).background(Color.Black.copy(alpha = 0.5f), RoundedCornerShape(10.dp)).padding(8.dp),
            )
            AttachmentState.UPLOADING ->
                CircularProgressIndicator(chip.padding(6.dp).size(18.dp), color = Color.White, strokeWidth = 2.dp)
            AttachmentState.READY ->
                if (attachment.kind == AttachmentKind.VIDEO) {
                    Icon(Glyphs.Play, contentDescription = null, tint = Color.White, modifier = chip.padding(10.dp).size(28.dp))
                }
        }
        if (attachment.kind == AttachmentKind.VIDEO || attachment.contentType == "image/gif") {
            val label = if (attachment.kind == AttachmentKind.VIDEO) {
                if (attachment.durationMs > 0u) durationText(attachment.durationMs.toLong()) else "Video"
            } else {
                "GIF"
            }
            Text(
                label,
                color = Color.White,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.align(Alignment.BottomStart).padding(6.dp).background(Color.Black.copy(alpha = 0.45f), CircleShape).padding(horizontal = 6.dp, vertical = 2.dp),
            )
        }
        if (more > 0) {
            Box(Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.45f)), contentAlignment = Alignment.Center) {
                Text("+$more", color = Color.White, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

/**
 * A small picture of a photo or video, for a list. One that isn't on this
 * phone is a blur. [wide]: in full, without round corners, with how long a
 * video is rather than that it's one.
 */
@Composable
internal fun Thumbnail(attachment: AttachmentView, messageId: String, modifier: Modifier = Modifier, wide: Boolean = false) {
    val blurred = remember(messageId, attachment.position, attachment.thumbnail) {
        attachment.thumbnail?.let { Pictures.thumbnail(it, "$messageId/${attachment.position}") }
    }
    val video = attachment.kind == AttachmentKind.VIDEO
    val shape = if (wide) RectangleShape else RoundedCornerShape(10.dp)
    BoxWithConstraints(modifier.clip(shape).background(tones().text.copy(alpha = 0.08f)), contentAlignment = Alignment.Center) {
        val path = attachment.localPath
        // Enough for a photo that's 4 to 3, whichever way up.
        val maxSide = maxOf(constraints.maxWidth, constraints.maxHeight).coerceAtMost(1600) * 4 / 3
        when {
            path != null -> LocalPicture(path, video, maxSide, blurred, Modifier.matchParentSize())
            blurred != null -> BlurredThumbnail(blurred, Modifier.matchParentSize())
        }
        if (video && wide) {
            val shadow = with(LocalDensity.current) { Shadow(Color.Black.copy(alpha = 0.6f), Offset(0f, 1.dp.toPx()), 2.5.dp.toPx()) }
            Text(
                durationText(attachment.durationMs.toLong()), fontSize = 12.sp, lineHeight = 14.sp, fontWeight = FontWeight.SemiBold, color = Color.White,
                style = TextStyle(shadow = shadow), modifier = Modifier.align(Alignment.BottomEnd).padding(end = 7.dp, bottom = 6.dp),
            )
        } else if (video) Icon(Glyphs.Play, contentDescription = null, tint = Color.White, modifier = Modifier.background(Color.Black.copy(alpha = 0.45f), CircleShape).padding(6.dp).size(16.dp))
    }
}

/**
 * A photo or a video's first frame from a file on this device, filling its
 * space. Until it's decoded, [placeholder] shows, blurred.
 */
@Composable
internal fun LocalPicture(
    path: String,
    video: Boolean,
    maxSide: Int,
    placeholder: Bitmap?,
    modifier: Modifier = Modifier,
    contentScale: ContentScale = ContentScale.Crop,
) {
    var bitmap by remember(path, maxSide) { mutableStateOf(Pictures.cached(path, maxSide)) }
    LaunchedEffect(path, maxSide) {
        if (bitmap == null) bitmap = Pictures.load(path, video, maxSide)
    }
    val shown = bitmap
    when {
        shown != null -> Image(remember(shown) { shown.asImageBitmap() }, contentDescription = null, modifier = modifier, contentScale = contentScale)
        placeholder != null -> BlurredThumbnail(placeholder, modifier)
    }
}

/** A message's tiny thumbnail, blurred so its few pixels don't show. */
@Composable
internal fun BlurredThumbnail(thumbnail: Bitmap, modifier: Modifier = Modifier) {
    Image(
        remember(thumbnail) { thumbnail.asImageBitmap() },
        contentDescription = null,
        modifier = modifier.blur(12.dp),
        contentScale = ContentScale.Crop,
    )
}

// ---- voice messages ----

/** A voice message: play or pause, the waveform with how much has played (tap it to jump), and its length. */
@Composable
internal fun VoiceNoteRow(attachment: AttachmentView, fetching: Boolean, color: Color, onDownload: () -> Unit) {
    val context = LocalContext.current
    val path = attachment.localPath
    val current = path != null && VoicePlayer.path == path
    Column(Modifier.width(AttachmentColumnWidth)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            when {
                path != null -> IconButton(onClick = { VoicePlayer.toggle(context, path) }, modifier = Modifier.size(40.dp)) {
                    val playing = current && VoicePlayer.playing
                    Icon(
                        if (playing) Glyphs.Pause else Glyphs.Play,
                        contentDescription = if (playing) "Pause voice message" else "Play voice message",
                        tint = color,
                        modifier = Modifier.size(30.dp),
                    )
                }
                attachment.state == AttachmentState.FAILED ->
                    Icon(Glyphs.Warning, contentDescription = null, tint = color, modifier = Modifier.padding(8.dp).size(24.dp))
                fetching -> CircularProgressIndicator(Modifier.padding(8.dp).size(24.dp), color = color, strokeWidth = 2.dp)
                else -> IconButton(onClick = onDownload, modifier = Modifier.size(40.dp)) {
                    Icon(Glyphs.Download, contentDescription = "Download voice message", tint = color)
                }
            }
            Waveform(
                attachment.waveform,
                progress = if (current) VoicePlayer.progress else 0f,
                color = color,
                modifier = Modifier
                    .weight(1f)
                    .height(28.dp)
                    .pointerInput(path) {
                        detectTapGestures { offset ->
                            if (path == null) return@detectTapGestures
                            if (VoicePlayer.path != path) VoicePlayer.toggle(context, path)
                            VoicePlayer.seek(path, offset.x / size.width)
                        }
                    },
            )
            Text(
                durationText(if (current) VoicePlayer.positionMs.toLong() else attachment.durationMs.toLong()),
                style = MaterialTheme.typography.labelSmall,
                color = color.copy(alpha = 0.8f),
            )
        }
        if (attachment.state == AttachmentState.FAILED) {
            Text(
                attachment.error ?: "This voice message can't be fetched.",
                style = MaterialTheme.typography.labelSmall,
                color = color.copy(alpha = 0.8f),
            )
        }
    }
}

/** Loudness over time as bars; the part already played is solid. */
@Composable
internal fun Waveform(levels: ByteArray, progress: Float, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val bar = 2.5.dp.toPx()
        val gap = 2.dp.toPx()
        val count = ((size.width + gap) / (bar + gap)).toInt().coerceAtLeast(1)
        waveformBars(levels, count).forEachIndexed { index, level ->
            val height = maxOf(3.dp.toPx(), level * size.height)
            val played = (index + 0.5f) / count <= progress
            drawRoundRect(
                color = color.copy(alpha = if (played) 1f else 0.4f),
                topLeft = Offset(index * (bar + gap), (size.height - height) / 2),
                size = Size(bar, height),
                cornerRadius = CornerRadius(bar / 2),
            )
        }
    }
}

/** [count] bars from the levels, 0 to 1, each the loudest of its stretch. */
internal fun waveformBars(levels: ByteArray, count: Int): List<Float> {
    if (levels.isEmpty()) return List(count) { 0.1f }
    return List(count) { index ->
        val start = index * levels.size / count
        val end = maxOf(start + 1, (index + 1) * levels.size / count).coerceAtMost(levels.size)
        (start until end).maxOf { levels[it].toInt() and 0xFF } / 255f
    }
}

// ---- files ----

/** A document: its icon, name and size, and whether it's here yet. Tapping opens it, or fetches it first. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun FileRow(
    attachment: AttachmentView,
    fetching: Boolean,
    outgoing: Boolean,
    color: Color,
    onOpen: () -> Unit,
    onDownload: () -> Unit,
    onLongPress: () -> Unit,
) {
    val context = LocalContext.current
    val detail = when (attachment.state) {
        AttachmentState.REMOTE -> if (fetching) "Downloading…" else "${sizeText(context, attachment.size)} · Download"
        AttachmentState.FAILED -> attachment.error ?: "This file can't be fetched."
        AttachmentState.UPLOADING -> "${sizeText(context, attachment.size)} · Sending…"
        AttachmentState.READY -> sizeText(context, attachment.size)
    }
    Row(
        Modifier
            .width(AttachmentColumnWidth)
            .clip(RoundedCornerShape(8.dp))
            .combinedClickable(
                onClick = {
                    when (attachment.state) {
                        AttachmentState.READY, AttachmentState.UPLOADING -> onOpen()
                        AttachmentState.REMOTE -> onDownload()
                        AttachmentState.FAILED -> Unit
                    }
                },
                onLongClick = onLongPress,
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            Modifier
                .size(40.dp)
                .background(if (outgoing) Color.White.copy(alpha = 0.18f) else Color.Black.copy(alpha = 0.06f), RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.Center,
        ) {
            if (fetching) {
                CircularProgressIndicator(Modifier.size(20.dp), color = color, strokeWidth = 2.dp)
            } else {
                Icon(Glyphs.Doc, contentDescription = null, tint = color)
            }
        }
        Column(Modifier.weight(1f)) {
            Text(
                attachment.fileName.ifEmpty { "File" },
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                color = color,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Text(detail, style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.75f), maxLines = 2)
        }
    }
}
