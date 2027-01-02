package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.paddingFromBaseline
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.AttachmentRef
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.core.AttachmentKind
import com.qwantarc.messenger.core.AttachmentState
import com.qwantarc.messenger.core.AttachmentView
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.SharedKind
import com.qwantarc.messenger.core.linkFromAddress
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import kotlin.math.roundToInt
import com.qwantarc.messenger.core.SharedPage as SharedMessages

// What a chat has besides words. The iPhone and Mac app has the same
// (SharedView.swift).

private val SharedKind.title: String
    get() = when (this) {
        SharedKind.MEDIA -> "Photos"
        SharedKind.FILES -> "Files"
        SharedKind.LINKS -> "Links"
    }

private val SharedKind.icon: ImageVector
    get() = when (this) {
        SharedKind.MEDIA -> Glyphs.Photo
        SharedKind.FILES -> Glyphs.Doc
        SharedKind.LINKS -> Glyphs.Link
    }

private val SharedKind.nothing: String
    get() = when (this) {
        SharedKind.MEDIA -> "No photos or videos in this chat yet."
        SharedKind.FILES -> "No files in this chat yet."
        SharedKind.LINKS -> "No links in this chat yet."
    }

/** One thing that was sent: a picture, a file or a link. A message may have several. */
private class Item(val key: String, val message: MessageView, val attachment: AttachmentView? = null, val link: String? = null)

/** What was sent in a month, the latest first. */
private class Month(val month: YearMonth, val items: List<Item>)

/** What a chat has of a kind, as far as it's been read; [next] is the message to read on from, if there's more. */
private class Things(val months: List<Month> = emptyList(), val next: String? = null) {
    fun with(page: SharedMessages?, kind: SharedKind): Things {
        val messages = page?.messages.orEmpty()
        val zone = ZoneId.systemDefault()
        val all = months.toMutableList()
        for (message in messages) {
            val items = itemsOf(message, kind)
            if (items.isEmpty()) continue
            val month = YearMonth.from(Instant.ofEpochMilli(message.sentAtMs).atZone(zone))
            val last = all.lastOrNull()
            // They come the latest first. One from a later month is from a
            // device whose clock is wrong: no month comes twice.
            if (last != null && month >= last.month) all[all.lastIndex] = Month(last.month, last.items + items) else all += Month(month, items)
        }
        return Things(all, if (page?.more == true) messages.lastOrNull()?.id else null)
    }

    private fun itemsOf(message: MessageView, kind: SharedKind): List<Item> = when (kind) {
        SharedKind.MEDIA, SharedKind.FILES ->
            message.attachments.filter { if (kind == SharedKind.MEDIA) it.isVisual else it.kind == AttachmentKind.FILE }
                .map { Item("${message.id}/${it.position}", message, attachment = it) }
        SharedKind.LINKS -> message.links.distinct().map { Item("${message.id}/$it", message, link = it) }
    }
}

/** What the last of a page needs under it, to come out from behind the switch. */
private val SWITCH_ROOM = 100.dp

/**
 * A chat's photos and videos, files and links, month by month, the latest
 * first, as far as this phone has them. Each opens the chat where it was sent.
 * [onPictures] hears whether there are pictures up to the top of the screen.
 */
@Composable
internal fun SharedPage(
    model: AppViewModel,
    conversationId: String,
    back: String,
    onBack: () -> Unit,
    onPictures: (Boolean) -> Unit,
    onOpen: (Destination) -> Unit,
) {
    val t = tones()
    var kind by rememberSaveable { mutableStateOf(SharedKind.MEDIA) }
    // Nothing of a kind until it's been looked for. What was looked at stays as it was left.
    val found = remember { mutableStateMapOf<SharedKind, Things>() }
    val lists = SharedKind.entries.associateWith { rememberLazyListState() }
    suspend fun read(kind: SharedKind) {
        val before = found[kind] ?: Things()
        found[kind] = before.with(model.shared(conversationId, kind, before.next), kind)
    }
    LaunchedEffect(kind) { if (found[kind] == null) read(kind) }

    fun open(message: MessageView) = onOpen(Destination(conversationId, message.threadRoot.takeUnless { message.alsoInChat }, message = message.id))

    val things = found[kind]
    val pictures = kind == SharedKind.MEDIA && things?.months?.isEmpty() != true
    SideEffect { onPictures(pictures && things != null) }
    val more: LazyListScope.() -> Unit = {
        things?.next?.let { next ->
            item(key = "more") {
                LaunchedEffect(next) { read(kind) }
                Spacer(Modifier.height(1.dp))
            }
        }
    }

    BackHandler(onBack = onBack)
    val page = rememberPage()
    Box(Modifier.fillMaxSize().background(t.home)) {
        Box(Modifier.fillMaxSize().keptAs(page).background(t.home)) {
            if (pictures) {
                PictureWall(model, conversationId, things, lists.getValue(kind), ::open, more)
                if (things != null) {
                    val shade = Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.45f), Color.Transparent))
                    Box(Modifier.fillMaxWidth().height(pageTop() + 94.dp).background(shade))
                }
            } else {
                ThingList(kind, back, onBack, things, lists.getValue(kind), ::open, more)
            }
        }
        if (pictures) {
            RoundBack(
                back, onBack, Modifier.windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal)).padding(start = 16.dp, top = pageTop()),
                size = 44.dp, glass = Modifier.darkGlass(page, CircleShape, Color(0xFF46464E).copy(alpha = 0.42f), Color.White.copy(alpha = 0.2f)),
            )
        }
        KindSwitch(kind, page) { kind = it }
    }
}

// ---- photos and videos ----

private val GAP = 3.dp

/** On a large screen. */
private val TALLEST = 480.dp

/** Pictures side by side; [month] is the one that they're the first of. */
private class WallRow(val items: List<Item>, val month: YearMonth? = null) {
    val key get() = items.first().key
}

/** The first of each month by itself, the others so many to a row. */
private fun Things.rows(across: Int): List<WallRow> {
    val rows = months.flatMap { month ->
        listOf(WallRow(month.items.take(1), month.month)) + month.items.drop(1).chunked(across).map { WallRow(it) }
    }
    // The rest of the last one is still to be read.
    val last = rows.lastOrNull()
    return if (next != null && last != null && last.month == null && last.items.size < across) rows.dropLast(1) else rows
}

/** The pictures from edge to edge. A month begins with a large one, its name across it. */
@Composable
private fun PictureWall(
    model: AppViewModel,
    conversationId: String,
    found: Things?,
    list: LazyListState,
    onOpen: (MessageView) -> Unit,
    more: LazyListScope.() -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val width = maxWidth
        val across = maxOf(2, (width / 240.dp).roundToInt())
        val rows = remember(found, across) { found?.rows(across).orEmpty() }
        LazyColumn(Modifier.fillMaxSize(), state = list, verticalArrangement = Arrangement.spacedBy(GAP), contentPadding = PaddingValues(bottom = SWITCH_ROOM)) {
            items(rows, key = { it.key }, contentType = { it.month != null }) { row ->
                // As drawn for a screen 390 wide: 372 high, then 195. A row
                // that isn't full takes the whole width too.
                fun of(count: Int) = (width - GAP * (count - 1)) / count
                val height = if (row.month != null) width * (372f / 390) else maxOf(of(across) * (195 / 193.5f), of(row.items.size) / 2)
                Box(Modifier.fillMaxWidth().height(min(height, TALLEST))) {
                    Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(GAP)) {
                        row.items.forEach { item ->
                            WallPicture(model, conversationId, item.message, item.attachment!!, Modifier.weight(1f)) { onOpen(item.message) }
                        }
                    }
                    row.month?.let { MonthTitle(it, width) }
                }
            }
            more()
        }
    }
}

/** A photo that isn't on this phone is fetched once it's seen, as in the chat. */
@Composable
private fun WallPicture(model: AppViewModel, conversationId: String, message: MessageView, picture: AttachmentView, modifier: Modifier, onOpen: () -> Unit) {
    val ref = remember(message.id, picture.position) { AttachmentRef(conversationId, message.id, picture.position) }
    LaunchedEffect(ref) { if (picture.kind == AttachmentKind.PHOTO && picture.state == AttachmentState.REMOTE) model.download(ref) }
    val path = picture.localPath ?: model.fetched[ref]
    val here = if (path == picture.localPath) picture else picture.copy(state = AttachmentState.READY, path = path)
    val what = if (picture.kind == AttachmentKind.VIDEO) "Video, ${durationText(picture.durationMs.toLong())}," else "Photo"
    val who = if (message.outgoing) "you" else LocalProfiles.current.nameOf(message.sender)
    val said = "$what from $who, ${listTime(message.sentAtMs, LocalToday.current)}"
    Box(
        modifier.fillMaxSize().clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen)
            .clearAndSetSemantics {
                contentDescription = said
                role = Role.Button
                onClick("Open in the chat") { onOpen(); true }
            },
    ) { Thumbnail(here, message.id, Modifier.fillMaxSize(), wide = true) }
}

/** A month's name, large, over its first picture. Its year is under it where it would be taken for a later one. */
@Composable
private fun BoxScope.MonthTitle(month: YearMonth, width: Dp) {
    val (name, year) = monthName(month, LocalToday.current)
    val density = LocalDensity.current
    val side = WindowInsets.displayCutout.only(WindowInsetsSides.Left).asPaddingValues().calculateLeftPadding(androidx.compose.ui.unit.LayoutDirection.Ltr)
    // As large as on the iPhone, whatever the text size, and smaller where that's too wide.
    val drawn = headingStyle(76, 76, tracking = -0.055f).copy(fontSize = with(density) { 76.dp.toSp() })
    val measurer = rememberTextMeasurer()
    val size = remember(name, width, density) {
        val wide = with(density) { measurer.measure(name, drawn, maxLines = 1, softWrap = false).size.width.toDp() }
        drawn.fontSize * ((width - side - 30.dp) / wide).coerceIn(0.5f, 1f)
    }
    val shadow = with(density) { Shadow(Color.Black.copy(alpha = 0.35f), Offset(0f, 2.dp.toPx()), 20.dp.toPx()) }
    Text(
        name, style = drawn.copy(fontSize = size, color = Color.White, shadow = shadow), maxLines = 1, softWrap = false,
        modifier = Modifier.align(Alignment.BottomStart).padding(start = 18.dp + side).paddingFromBaseline(bottom = 47.dp)
            .semantics {
                heading()
                if (year != null) contentDescription = "$name $year"
            },
    )
    if (year != null) {
        val close = with(density) { Shadow(Color.Black.copy(alpha = 0.5f), Offset(0f, 1.dp.toPx()), 5.dp.toPx()) }
        Text(
            year, style = TextStyle(shadow = close), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Color.White.copy(alpha = 0.92f),
            modifier = Modifier.align(Alignment.BottomStart).padding(start = 22.dp + side).paddingFromBaseline(bottom = 17.dp).clearAndSetSemantics {},
        )
    }
}

// ---- files and links ----

/** Files or links under the months they were sent in. */
@Composable
private fun ThingList(
    kind: SharedKind,
    back: String,
    onBack: () -> Unit,
    found: Things?,
    list: LazyListState,
    onOpen: (MessageView) -> Unit,
    more: LazyListScope.() -> Unit,
) {
    val t = tones()
    val today = LocalToday.current
    HeaderPage(moved = { list.moved }, header = {
        BigHeader(kind.title, back, onBack, Modifier.padding(start = 16.dp, end = 16.dp, top = pageTop()), size = 44.dp)
    }) { top ->
        Box(Modifier.matchParentSize().background(t.home))
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = remember(top) { top.withBottom(SWITCH_ROOM) }) {
            found?.months?.forEachIndexed { i, month ->
                item(key = month.month.toString(), contentType = "month") {
                    val (name, year) = monthName(month.month, today)
                    ListHeading(listOfNotNull(name, year).joinToString(" "), first = i == 0)
                }
                items(month.items, key = { it.key }, contentType = { "thing" }) { ThingRow(it) { onOpen(it.message) } }
            }
            if (found?.months?.isEmpty() == true) item(key = "none") { NothingHere(kind.nothing) }
            more()
        }
    }
}

@Composable
private fun ThingRow(item: Item, onOpen: () -> Unit) {
    val context = LocalContext.current
    val who = if (item.message.outgoing) "You" else LocalProfiles.current.nameOf(item.message.sender)
    val sent = "$who, ${sentDay(item.message.sentAtMs)}"
    Row(
        Modifier.fillMaxWidth().clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen).padding(horizontal = 20.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(13.dp),
    ) {
        val file = item.attachment
        val link = item.link
        if (file != null) {
            Box(Modifier.size(42.dp).background(tintOf(file.fileName), RoundedCornerShape(13.dp)), contentAlignment = Alignment.Center) {
                Icon(Glyphs.Doc, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(22.dp))
            }
            ThingWords(file.fileName.ifEmpty { "File" }, "$sent, ${sizeText(context, file.size)}")
        } else if (link != null) {
            val preview = item.message.preview?.takeIf { it.url == link }
            SiteTile(remember(link) { preview?.site ?: linkFromAddress(link).site }, size = 42.dp)
            val title = preview?.title.orEmpty()
            if (title.isEmpty()) ThingWords(bareAddress(link), sent) else ThingWords(title, "$sent, ${siteOf(link)}")
        }
    }
}

@Composable
private fun ThingWords(title: String, detail: String) {
    val t = tones()
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(title, fontSize = 16.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold, color = t.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(detail, fontSize = 13.sp, lineHeight = 17.sp, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Without what every one begins with. */
private fun bareAddress(link: String): String =
    link.replaceFirst(Regex("^https?://", RegexOption.IGNORE_CASE), "").replaceFirst(Regex("^www\\.", RegexOption.IGNORE_CASE), "").removeSuffix("/")

/** Sheets, documents, pictures and sound can be told apart at a glance. */
private fun tintOf(name: String): Color = when (name.substringAfterLast('.', "").lowercase()) {
    "xls", "xlsx", "csv", "numbers", "ods" -> Palette.TileMint
    "pdf", "ppt", "pptx", "key", "odp" -> Palette.TilePeach
    "jpg", "jpeg", "png", "heic", "gif", "svg", "webp", "mp4", "mov" -> Palette.TileSky
    "mp3", "m4a", "wav", "ogg", "flac" -> Palette.TilePink
    "zip", "rar", "7z", "tar", "gz", "apk", "dmg" -> Palette.TileApricot
    else -> Palette.TileLavender
}

// ---- the switch ----

/** Photos, files or links. It floats over them, on the screen's lower edge. */
@Composable
private fun BoxScope.KindSwitch(kind: SharedKind, page: GraphicsLayer?, onPick: (SharedKind) -> Unit) {
    val words = TextStyle(fontSize = 15.5.sp, fontWeight = FontWeight.SemiBold)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val names = remember(density) { SharedKind.entries.associateWith { with(density) { measurer.measure(it.title, words, maxLines = 1).size.width.toDp() } } }
    val between = 2.dp
    // The chosen one has its icon, too. The places are worked out from this,
    // so the capsule and the names move as one.
    fun width(item: SharedKind) = 38.dp + names.getValue(item) + if (item == kind) 28.dp else 0.dp
    fun <T> move() = spring<T>(dampingRatio = 0.7f, stiffness = 224f)
    val left by animateDpAsState(SharedKind.entries.takeWhile { it != kind }.fold(0.dp) { at, item -> at + width(item) + between }, move(), label = "capsule")
    val length by animateDpAsState(width(kind), move(), label = "length")
    val haptics = LocalHapticFeedback.current

    val nav = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Box(
        Modifier
            .align(Alignment.BottomCenter)
            .padding(bottom = maxOf(26.dp, nav + 2.dp))
            .shadow(20.dp, CircleShape, clip = false)
            .darkGlass(page, CircleShape, Color(0xFF26262C).copy(alpha = 0.72f), Color.White.copy(alpha = 0.22f))
            .padding(6.dp),
    ) {
        Box(Modifier.offset(x = left).size(length, 46.dp).background(Palette.Marigold, CircleShape))
        Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(between)) {
            SharedKind.entries.forEach { item ->
                val chosen = item == kind
                val wide by animateDpAsState(width(item), move(), label = "part")
                val open by animateFloatAsState(if (chosen) 1f else 0f, move(), label = "icon")
                val color = if (chosen) Palette.Ink else Color(0xFFF3F2EE)
                fun pick() {
                    if (!chosen) haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onPick(item)
                }
                Row(
                    Modifier.size(wide, 46.dp).clip(CircleShape)
                        .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, role = Role.Tab) { pick() }
                        .clearAndSetSemantics {
                            contentDescription = item.title
                            role = Role.Tab
                            selected = chosen
                            onClick { pick(); true }
                        }
                        .padding(start = 19.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.width((28.dp * open).coerceAtLeast(0.dp)).alpha(open.coerceIn(0f, 1f))) {
                        if (open > 0f) Icon(item.icon, contentDescription = null, tint = color, modifier = Modifier.size(20.dp))
                    }
                    Text(item.title, style = words, color = color, maxLines = 1, softWrap = false)
                }
            }
        }
    }
}
