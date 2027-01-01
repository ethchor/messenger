package com.qwantarc.messenger.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.LaterMessage
import com.qwantarc.messenger.core.LaterProblem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// The messages that wait for their time, at the end of their chat: dashed
// bubbles that say when they go, or why one didn't. The list of all chats'
// is in LaterScreen.kt. The iPhone app has the same (WaitingBubble.swift).

/** Its place among the chat's messages. Once it's sent it's one of those, with the id it has already. */
internal val LaterMessage.row: String get() = "later-$id"

private val BUBBLE = RoundedCornerShape(topStart = 22.dp, topEnd = 22.dp, bottomEnd = 8.dp, bottomStart = 22.dp)

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun WaitingBubble(
    message: LaterMessage,
    change: WaitingChange,
    /** In its thread it doesn't say that it's for one. */
    inThread: Boolean = false,
) {
    val haptics = LocalHapticFeedback.current
    val ways = change.ways(message)
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), horizontalArrangement = Arrangement.End) {
        WaitingWords(
            message, inThread,
            Modifier.clip(BUBBLE).combinedClickable(
                role = Role.Button,
                onLongClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    change.held = message
                },
                onClick = { change.held = message },
            ).semantics { customActions = ways.map { way -> CustomAccessibilityAction(way.title) { way.action(); true } } },
        )
    }
}

/** The bubble itself. */
@Composable
private fun WaitingWords(message: LaterMessage, inThread: Boolean, modifier: Modifier = Modifier, words: Modifier = Modifier) {
    val t = tones()
    val color = if (message.problem != null) t.danger else if (isDark()) Palette.Marigold else Color(0xFF7A5600)
    // They grow with the text beside them.
    val icon = with(LocalDensity.current) { 13.sp.toDp() }
    Column(
        modifier.widthIn(max = 300.dp).drawBehind {
            val line = 1.5.dp.toPx()
            val dashes = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 1.5.dp.toPx()))
            translate(line / 2, line / 2) {
                drawOutline(BUBBLE.createOutline(Size(size.width - line, size.height - line), layoutDirection, this), color.copy(alpha = 0.62f), style = Stroke(line, pathEffect = dashes))
            }
        }.padding(start = 14.dp, end = 13.dp, top = 8.dp, bottom = 7.dp),
    ) {
        if (message.threadRoot != null && !inThread) {
            Row(Modifier.padding(bottom = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Glyphs.InThread, contentDescription = null, tint = t.text.copy(alpha = 0.8f), modifier = Modifier.size(icon))
                Text(if (message.alsoInChat) "In a thread and the chat" else "In a thread", color = t.text.copy(alpha = 0.8f), fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            }
        }
        message.replyTo?.let {
            QuotedReply(it, t.text, ground = t.text.copy(alpha = 0.08f))
            Spacer(Modifier.height(4.dp))
        }
        Box(words) { LaterWords(message, t.text) }
        // When it goes, or why it can't.
        Row(Modifier.align(Alignment.End).padding(top = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            // "Tomorrow" is "Today" once it's midnight.
            val now = everyMinute()
            if (message.silent) Icon(Glyphs.Silent, contentDescription = "Without a sound", tint = color, modifier = Modifier.size(icon))
            Icon(if (message.problem == null) Glyphs.ClockSmall else Glyphs.WarningSmall, contentDescription = null, tint = color, modifier = Modifier.size(icon))
            Text(
                message.problem?.inShort(missed = message.sendAtMs <= now) ?: dayAndTime(message.sendAtMs, now),
                fontSize = 12.sp, lineHeight = 15.sp, fontWeight = FontWeight.Medium, color = color, textAlign = TextAlign.End,
            )
        }
    }
}

/** What a message that waits says: its text, or its poll. Links do nothing yet, and nobody can vote: it isn't sent. */
@Composable
internal fun LaterWords(message: LaterMessage, color: Color) {
    val secondary = tones().secondary
    val pressed = remember(message.id) { PressedLink() }
    val poll = message.poll
    if (poll == null) return MessageParts(message.text, message.blocks, color, pressed)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Poll", fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = secondary)
        MessageParts(poll.question, poll.questionBlocks, color, pressed)
        poll.options.forEach { Text("• ${it.text}", fontSize = 14.5.sp, color = secondary) }
    }
}

/** Why it doesn't go by itself, and what to do about it. */
internal fun LaterProblem.words(): String = when (this) {
    LaterProblem.LATE -> "It didn't go out: none of your devices was on and online at its time. Send it now, or pick another time."
    LaterProblem.NEW_SAFETY_NUMBER -> "Their safety number has changed since you wrote this. Compare it first if this is sensitive."
    LaterProblem.BLOCKED -> "You blocked them. Unblock them to send it."
    LaterProblem.ONLY_ADMINS -> "Only admins can send messages in this group now."
    LaterProblem.FELL_BEHIND -> "This device fell behind in the chat, so it can't send here."
    LaterProblem.ENDED -> "The chat has ended, or you're not in it any more."
}

/** In a few words, under the message. Something can be in the way before its time, too. */
private fun LaterProblem.inShort(missed: Boolean): String {
    val why = when (this) {
        LaterProblem.LATE -> "your phone was off"
        LaterProblem.NEW_SAFETY_NUMBER -> "new safety number"
        LaterProblem.BLOCKED -> "you blocked them"
        LaterProblem.ONLY_ADMINS -> "only admins can write"
        LaterProblem.FELL_BEHIND -> "this device fell behind"
        LaterProblem.ENDED -> "the chat has ended"
    }
    return (if (missed) "Not sent, " else "Won't go, ") + why
}

// ---- what can be done about it ----

/** What's being done about a message that waits. */
internal class WaitingChange(private val model: AppViewModel, private val scope: CoroutineScope) {
    /** Lifted over the chat, with what can be done about it. */
    var held by mutableStateOf<LaterMessage?>(null)
    var rewriting by mutableStateOf<LaterMessage?>(null)
    var retiming by mutableStateOf<LaterMessage?>(null)
    var dropping by mutableStateOf<LaterMessage?>(null)

    /** How many changes were made: whoever lists them reads them again. */
    var made by mutableIntStateOf(0)
        private set

    class Way(val title: String, val icon: ImageVector, val danger: Boolean = false, val action: () -> Unit)

    fun ways(message: LaterMessage): List<Way> = buildList {
        if (message.canSend) add(Way(if (message.problem == LaterProblem.NEW_SAFETY_NUMBER) "Send anyway" else "Send now", Glyphs.Up) { make { model.sendLaterNow(message) } })
        add(Way("Change time", Glyphs.Later) { retiming = message })
        // A poll can't be edited.
        if (message.poll == null) add(Way("Edit", Glyphs.Pencil) { rewriting = message })
        add(Way("Delete", Glyphs.Trash, danger = true) { dropping = message })
    }

    fun say(message: LaterMessage, text: String) = make { model.changeLater(message, text = text) }

    fun move(message: LaterMessage, atMs: Long) = make { model.changeLater(message, atMs = atMs) }

    fun drop(message: LaterMessage) = make { model.cancelLater(message) }

    private fun make(change: suspend () -> Unit) {
        scope.launch {
            change()
            made++
        }
    }
}

@Composable
internal fun rememberWaitingChange(model: AppViewModel): WaitingChange {
    val scope = rememberCoroutineScope()
    return remember(model) { WaitingChange(model, scope) }
}

/** A waiting message that's tapped is lifted over the chat, with what can be done about it. [waiting] are those there are now. */
@Composable
internal fun HoldsWaiting(change: WaitingChange, waiting: List<LaterMessage>, inThread: Boolean = false) {
    // As it is now. Null once it's gone, sent by then or dropped elsewhere.
    val held = change.held?.let { held -> waiting.firstOrNull { it.id == held.id } }
    LaunchedEffect(held == null) { if (held == null) change.held = null }
    if (held != null) {
        HeldPage(onDismiss = { change.held = null }) {
            // A long one scrolls, for what can be done about it to stay in sight.
            WaitingWords(held, inThread, Modifier.heldBubble(BUBBLE).background(chatSheetColor()), Modifier.heightIn(max = 220.dp).verticalScroll(rememberScrollState()))
            HeldCard {
                val problem = held.problem
                if (problem == null) HeldNote(SEND_LATER_NOTE) else HeldNote(problem.words(), dayAndTime(held.sendAtMs))
                val ways = change.ways(held)
                ways.forEach { way ->
                    MenuAction(way.title, way.icon, danger = way.danger, last = way === ways.last()) {
                        change.held = null
                        way.action()
                    }
                }
            }
        }
    }
    ChangesWaiting(change)
}

/** Other words, another time, or none at all: what each of them asks for. */
@Composable
internal fun ChangesWaiting(change: WaitingChange) {
    change.rewriting?.let { message ->
        var text by remember(message.id) { mutableStateOf(message.text) }
        AlertDialog(
            onDismissRequest = { change.rewriting = null },
            title = { Text("Edit message") },
            text = { OutlinedTextField(value = text, onValueChange = { text = it }) },
            confirmButton = {
                TextButton(enabled = text.isNotBlank(), onClick = {
                    change.rewriting = null
                    change.say(message, text.trim())
                }) { Text("Save") }
            },
            dismissButton = { TextButton(onClick = { change.rewriting = null }) { Text("Cancel") } },
        )
    }
    change.retiming?.let { message ->
        TimeSheet(TimeFor.Sending, picked = message.sendAtMs, onPick = { change.move(message, it) }) { change.retiming = null }
    }
    change.dropping?.let { message ->
        ConfirmSheet(
            "Delete this message?", "It won't be sent. It goes from your other devices too.", "Delete",
            onConfirm = {
                change.dropping = null
                change.drop(message)
            },
        ) { change.dropping = null }
    }
}
