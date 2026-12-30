package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.LaterMessage
import com.qwantarc.messenger.core.LaterProblem
import kotlinx.coroutines.launch

/**
 * The messages that wait for their time, in one chat ([conversationId]) or in
 * all of them: each can be changed, sent now or dropped, and says so if it
 * can't go by itself.
 */
@Composable
internal fun LaterPage(state: UiState, model: AppViewModel, conversationId: String?, back: String, onBack: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    var waiting by remember { mutableStateOf<List<LaterMessage>?>(null) }
    var changes by remember { mutableIntStateOf(0) }
    // Again as chats change, which one that goes out does, and as time passes.
    val now = everyMinute()
    LaunchedEffect(state.conversations, changes, now) { model.laterMessages(conversationId)?.let { waiting = it } }
    var rewriting by remember { mutableStateOf<LaterMessage?>(null) }
    var retiming by remember { mutableStateOf<LaterMessage?>(null) }
    var dropping by remember { mutableStateOf<LaterMessage?>(null) }

    fun change(work: suspend () -> Unit) {
        scope.launch {
            work()
            changes++
        }
    }

    BackHandler(onBack = onBack)
    KitPage("Messages to send later", onBack, back) {
        val list = waiting
        list?.forEach { message ->
            LaterCard(
                message,
                chat = if (conversationId != null) null else state.conversations.firstOrNull { it.id == message.conversationId }?.let(state.profiles::nameOf),
                onSend = { change { model.sendLaterNow(message) } },
                onTime = { retiming = message },
                onWords = if (message.poll == null) ({ rewriting = message }) else null,
                onDrop = { dropping = message },
            )
        }
        if (list != null && list.isEmpty()) {
            Text(
                "Nothing waits to go out. Hold the send button to pick a time for a message.",
                fontSize = 14.5.sp, color = t.secondary, textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 40.dp),
            )
        }
        if (conversationId == null && state.conversations.any { it.locked && it.later > 0u }) {
            KitFoot("Some wait in a locked chat too. Open the chat to see them.")
        }
        if (!list.isNullOrEmpty()) {
            KitFoot("One of your devices has to be on at the time, and online. If none was, the message waits for your OK.")
        }
    }

    rewriting?.let { message ->
        var text by remember(message.id) { mutableStateOf(message.text) }
        AlertDialog(
            onDismissRequest = { rewriting = null },
            title = { Text("Edit message") },
            text = { OutlinedTextField(value = text, onValueChange = { text = it }) },
            confirmButton = {
                TextButton(enabled = text.isNotBlank(), onClick = {
                    rewriting = null
                    change { model.changeLater(message, text = text.trim()) }
                }) { Text("Save") }
            },
            dismissButton = { TextButton(onClick = { rewriting = null }) { Text("Cancel") } },
        )
    }
    retiming?.let { message ->
        WhenSheet("Send later", TimeFor.Sending, picked = message.sendAtMs, onPick = { change { model.changeLater(message, atMs = it) } }) { retiming = null }
    }
    dropping?.let { message ->
        ConfirmSheet(
            "Delete this message?", "It won't be sent. It goes from your other devices too.", "Delete",
            onConfirm = {
                dropping = null
                change { model.cancelLater(message) }
            },
        ) { dropping = null }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LaterCard(
    message: LaterMessage,
    /** Whose chat it's for, where that isn't clear. */
    chat: String?,
    onSend: () -> Unit,
    onTime: () -> Unit,
    /** Null for a poll, which can't be edited. */
    onWords: (() -> Unit)?,
    onDrop: () -> Unit,
) {
    val t = tones()
    val problem = message.problem
    KitPanel {
        if (chat != null) Text("To $chat", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        message.replyTo?.let { reply ->
            Column(Modifier.fillMaxWidth().background(t.text.copy(alpha = 0.06f), RoundedCornerShape(8.dp)).padding(8.dp)) {
                Text(LocalProfiles.current.nameOf(reply.sender), fontSize = 12.sp, fontWeight = FontWeight.Bold, color = t.text)
                Text(reply.text, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, color = t.text)
            }
        }
        // Links do nothing here: it isn't sent yet.
        val pressed = remember(message.id) { PressedLink() }
        val poll = message.poll
        if (poll == null) {
            MessageParts(message.text, message.blocks, t.text, pressed)
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Poll", fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = t.secondary)
                MessageParts(poll.question, poll.questionBlocks, t.text, pressed)
                poll.options.forEach { Text("• ${it.text}", fontSize = 14.5.sp, color = t.secondary) }
            }
        }
        val how = listOfNotNull(
            dayAndTime(message.sendAtMs),
            "without a sound".takeIf { message.silent },
            when {
                message.threadRoot == null -> null
                message.alsoInChat -> "in a thread and the chat"
                else -> "in a thread"
            },
        ).joinToString(" · ")
        Line(Glyphs.Clock, how, t.secondary)
        if (problem != null) Line(Glyphs.Warning, problem.words(), t.danger)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (message.canSend) SmallButton(if (problem == LaterProblem.NEW_SAFETY_NUMBER) "Send anyway" else "Send now", filled = true, onClick = onSend)
            SmallButton("Change time", onClick = onTime)
            if (onWords != null) SmallButton("Edit", onClick = onWords)
            SmallButton("Delete", color = t.danger, onClick = onDrop)
        }
    }
}

/** Why it doesn't go by itself, and what to do about it. */
private fun LaterProblem.words(): String = when (this) {
    LaterProblem.LATE -> "It didn't go out: none of your devices was on and online at its time. Send it now, or pick another time."
    LaterProblem.NEW_SAFETY_NUMBER -> "Their safety number has changed since you wrote this. Compare it first if this is sensitive."
    LaterProblem.BLOCKED -> "You blocked them. Unblock them to send it."
    LaterProblem.ONLY_ADMINS -> "Only admins can send messages in this group now."
    LaterProblem.FELL_BEHIND -> "This device fell behind in the chat, so it can't send here."
    LaterProblem.ENDED -> "The chat has ended, or you're not in it any more."
}

@Composable
private fun Line(icon: ImageVector, text: String, color: Color) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.padding(top = 2.dp).size(14.dp))
        Text(text, fontSize = 13.5.sp, lineHeight = 18.sp, color = color)
    }
}

/** One of a few things to do with a card, under it. */
@Composable
internal fun SmallButton(label: String, filled: Boolean = false, color: Color? = null, onClick: () -> Unit) {
    val t = tones()
    Text(
        label, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, color = if (filled) Palette.Ink else color ?: t.text,
        modifier = Modifier.clip(CircleShape)
            .then(if (filled) Modifier.background(Palette.Marigold) else Modifier.border(1.5.dp, t.line, CircleShape))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 9.dp),
    )
}

/** Over the box in a chat with messages that wait; [stuck]: one can't go by itself. */
@Composable
internal fun WaitingBar(count: Int, stuck: Boolean, onOpen: () -> Unit) {
    Row(
        Modifier.padding(start = 10.dp, end = 10.dp, top = 6.dp).fillMaxWidth().clip(RoundedCornerShape(18.dp))
            .background(incomingBubble(isDark())).clickable(role = Role.Button, onClick = onOpen)
            .heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val tint = if (stuck) tones().danger else Palette.Marigold
        Icon(if (stuck) Glyphs.Warning else Glyphs.Clock, contentDescription = null, tint = tint, modifier = Modifier.size(18.dp))
        Text(
            when {
                stuck -> "A message didn't go out"
                count == 1 -> "1 message to send later"
                else -> "$count messages to send later"
            },
            fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = tones().text, modifier = Modifier.weight(1f),
        )
        KitChevron()
    }
}
