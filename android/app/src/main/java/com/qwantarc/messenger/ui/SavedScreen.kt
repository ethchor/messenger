package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.SavedMessage
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.launch

// Messages one saved for oneself, with a reminder or without. The iPhone and
// Mac app has the same (SavedView.swift).

/** What one can do to keep a message for oneself, in its menu. */
internal class SaveActions(
    val save: (MessageView) -> Unit,
    val unsave: (MessageView) -> Unit,
    /** Asks for a time first. */
    val remind: (MessageView) -> Unit,
)

/** Nothing is kept in vanish mode, and there's nothing to keep of a notice. */
internal val MessageView.canBeSaved: Boolean
    get() = !system && !deleted && !vanish

@Composable
internal fun rememberSaveActions(model: AppViewModel, conversationId: String): SaveActions {
    val scope = rememberCoroutineScope()
    var reminding by remember(conversationId) { mutableStateOf<MessageView?>(null) }
    reminding?.let { message -> RemindSheet(message, onPick = { at -> scope.launch { model.save(conversationId, message.id, at) } }) { reminding = null } }
    return remember(model, conversationId) {
        SaveActions(
            save = { message -> scope.launch { model.save(conversationId, message.id, null) } },
            unsave = { message -> scope.launch { model.unsave(message.id) } },
            remind = { reminding = it },
        )
    }
}

/** Asks when to be reminded of [message]. Null is not at all, for one with a reminder. */
@Composable
private fun RemindSheet(message: MessageView, onPick: (Long?) -> Unit, onDismiss: () -> Unit) {
    TimeSheet(
        TimeFor.Reminding, picked = message.remindAtMs,
        onNone = if (message.remindAtMs == null) null else ({ onPick(null) }),
        onPick = { onPick(it) }, onDismiss = onDismiss,
    )
}

/** Those for a day, or for now. */
private class SavedGroup(val title: String, val items: List<SavedMessage>, val hasCome: Boolean = false)

/** First those whose reminder has come, then by the day they're for. */
private fun List<SavedMessage>.byWhen(now: Long, today: LocalDate): List<SavedGroup> {
    val (timed, rest) = partition { it.message.remindAtMs != null }
    val (come, toCome) = timed.partition { it.message.remindAtMs!! <= now }
    return buildList {
        if (come.isNotEmpty()) add(SavedGroup("Now", come, hasCome = true))
        toCome.sortedBy { it.message.remindAtMs }.groupBy { dueDay(it.message.remindAtMs!!, today) }.forEach { (day, items) -> add(SavedGroup(day, items)) }
        if (rest.isNotEmpty()) add(SavedGroup("Any time", rest))
    }
}

/**
 * The messages one saved, in one chat ([conversationId]) or in all of them, as
 * a list to tick off. What's ticked stays there, for another tap to take it
 * back, and goes once the page is left. A tap on a message opens it where it
 * was said.
 */
@Composable
internal fun SavedPage(state: UiState, model: AppViewModel, conversationId: String?, back: String, onBack: () -> Unit, onOpen: (Destination) -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val profiles = LocalProfiles.current
    val today = LocalToday.current
    var saved by remember { mutableStateOf<List<SavedMessage>?>(null) }
    var ticked by remember { mutableStateOf(emptySet<String>()) }
    var changes by remember { mutableIntStateOf(0) }
    val now = everyMinute()
    LaunchedEffect(state.conversations, changes, now) { model.savedMessages(conversationId)?.let { saved = it } }
    var reminding by remember { mutableStateOf<SavedMessage?>(null) }

    fun change(work: suspend () -> Unit) {
        scope.launch {
            work()
            changes++
        }
    }
    // What's ticked is done with, here and on the other devices.
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
        val done = ticked
        if (done.isNotEmpty()) {
            scope.launch {
                model.tickOff(done)
                saved = saved?.filterNot { it.message.id in done }
                ticked -= done
            }
        }
    }
    DisposableEffect(Unit) { onDispose { model.tickOffLater(ticked) } }

    /** Who said it, and where: in a chat's own list the chat is clear. */
    fun source(item: SavedMessage): String {
        val who = if (item.message.outgoing) "You" else profiles.nameOf(item.message.sender)
        val chat = if (conversationId != null) null else state.conversations.firstOrNull { it.id == item.conversationId }
        return if (chat == null) who else whoAndWhere(who, item.message.outgoing, profiles.nameOf(chat), chat.kind == ConversationKind.GROUP)
    }

    BackHandler(onBack = onBack)
    val list = rememberLazyListState()
    HeaderPage(moved = { list.moved }, header = {
        BigHeader("Saved", back, onBack, Modifier.padding(start = 18.dp, end = 18.dp, top = pageTop(24.dp)))
    }) { top ->
        Box(Modifier.matchParentSize().background(t.home))
        // Over what's opened from You there's the tab bar.
        val foot = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + if (conversationId == null) 90.dp else 40.dp
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = remember(top, foot) { top.withBottom(foot) }) {
            val all = saved ?: return@LazyColumn
            all.byWhen(now, today).forEachIndexed { i, group ->
                item(key = group.title, contentType = "day") { ListHeading(group.title, first = i == 0) }
                items(group.items, key = { it.message.id }, contentType = { "message" }) { item ->
                    val at = item.message.remindAtMs
                    SavedRow(
                        item.message,
                        source = source(item),
                        time = at?.let { if (group.hasCome) dueSince(it, today) else clockTime(Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault())) },
                        hasCome = group.hasCome,
                        ticked = item.message.id in ticked,
                        onTick = {
                            haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                            ticked = if (item.message.id in ticked) ticked - item.message.id else ticked + item.message.id
                        },
                        onOpen = { onOpen(Destination(item.conversationId, item.message.threadRoot.takeUnless { item.message.alsoInChat }, message = item.message.id)) },
                        onRemind = { reminding = item },
                        onRemove = { change { model.unsave(item.message.id) } },
                    )
                }
            }
            item(key = "foot") {
                if (all.isEmpty()) NothingHere("Nothing saved. Hold a message and choose Save to find it here again.")
                Box(Modifier.padding(start = 14.dp, end = 14.dp, top = 18.dp)) {
                    KitFoot(
                        (if (all.isEmpty()) "" else "Hold a message to set a reminder or to remove it. ") +
                            "Only you know what you saved. It's the same on all your devices." +
                            // Only that there may be some: which chats have any is theirs to say.
                            if (conversationId == null && state.conversations.any { it.locked }) " What you saved in a locked chat is in that chat's info." else "",
                    )
                }
            }
        }
    }

    reminding?.let { item ->
        RemindSheet(item.message, onPick = { at -> change { model.save(item.conversationId, item.message.id, at) } }) { reminding = null }
    }
}

/** [source]: who said it, and where. [time]: when it's for, or since when. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun SavedRow(
    message: MessageView,
    source: String,
    time: String?,
    hasCome: Boolean,
    ticked: Boolean,
    onTick: () -> Unit,
    onOpen: () -> Unit,
    onRemind: () -> Unit,
    onRemove: () -> Unit,
) {
    val t = tones()
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().padding(start = 11.dp, end = 20.dp)) {
        // More to hit than there's to see.
        Box(
            Modifier.size(46.dp, 47.dp)
                .toggleable(ticked, interactionSource = remember { MutableInteractionSource() }, indication = null, role = Role.Checkbox) { onTick() }
                .semantics { contentDescription = "Done" }
                .padding(start = 9.dp, top = 9.dp),
        ) { TickCircle(hasCome, ticked) }
        Box(Modifier.padding(start = 6.dp).weight(1f)) {
            Row(
                Modifier.fillMaxWidth()
                    .combinedClickable(
                        interactionSource = remember { MutableInteractionSource() }, indication = null,
                        onClickLabel = "Open in the chat", onLongClickLabel = "Reminder, or remove", role = Role.Button,
                        onLongClick = { menu = true }, onClick = onOpen,
                    )
                    .padding(top = 10.dp, bottom = 11.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(
                        message.poll?.let { "Poll: ${it.question}" } ?: message.previewText,
                        fontSize = 17.sp, lineHeight = 22.sp, maxLines = 3, overflow = TextOverflow.Ellipsis,
                        color = if (ticked) t.ticked else t.text, textDecoration = if (ticked) TextDecoration.LineThrough else null,
                    )
                    Text(
                        buildAnnotatedString {
                            append(source)
                            if (time != null && !ticked) {
                                append(", ")
                                if (hasCome) withStyle(SpanStyle(color = t.waits, fontWeight = FontWeight.SemiBold)) { append(time) } else append(time)
                            }
                        },
                        fontSize = 14.sp, lineHeight = 18.sp, color = t.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    )
                }
                message.attachments.firstOrNull { it.isVisual }?.let { Thumbnail(it, message.id, Modifier.size(44.dp).alpha(if (ticked) 0.5f else 1f)) }
            }
            PopMenu(menu, { menu = false }) {
                PopMenuItem("Show in chat", Glyphs.Bubble, first = true) { menu = false; onOpen() }
                PopMenuItem(if (message.remindAtMs == null) "Remind me" else "Change reminder", Glyphs.Bell) { menu = false; onRemind() }
                PopMenuItem("Remove from saved", Glyphs.BookmarkFilled) { menu = false; onRemove() }
            }
        }
    }
}

/** A ring to tick: marigold once it's time. */
@Composable
private fun TickCircle(hasCome: Boolean, ticked: Boolean) {
    val t = tones()
    val much by animateFloatAsState(if (ticked) 1f else 0f, spring(dampingRatio = 0.7f, stiffness = 440f), label = "tick")
    val ring = if (hasCome) t.waits else t.ring
    Canvas(Modifier.size(28.dp)) {
        val line = 2.dp.toPx()
        if (much < 1f) drawCircle(ring, size.width / 2 - line / 2, style = Stroke(line), alpha = (1 - much).coerceIn(0f, 1f))
        if (much <= 0f) return@Canvas
        drawCircle(Palette.Marigold, size.width / 2 * (0.5f + much / 2), alpha = much.coerceIn(0f, 1f))
        if (t.stampLine != Color.Transparent) drawCircle(t.stampLine, size.width / 2 - 0.75.dp.toPx(), style = Stroke(1.5.dp.toPx()), alpha = much.coerceIn(0f, 1f))
        // As drawn in a box of 24, here 19 wide in the middle.
        val unit = 19.dp.toPx() / 24
        val from = (size.width - 19.dp.toPx()) / 2
        fun at(x: Float, y: Float) = Offset(from + x * unit, from + y * unit)
        val (start, turn, end) = listOf(at(5.5f, 12.6f), at(9.9f, 17f), at(18.7f, 7.4f))
        val short = (turn - start).getDistance() / ((turn - start).getDistance() + (end - turn).getDistance())
        val check = Path().apply {
            moveTo(start.x, start.y)
            val first = lerp(start, turn, (much / short).coerceIn(0f, 1f))
            lineTo(first.x, first.y)
            if (much > short) lerp(turn, end, ((much - short) / (1 - short)).coerceIn(0f, 1f)).let { lineTo(it.x, it.y) }
        }
        drawPath(check, Palette.Ink, style = Stroke(2.2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}
