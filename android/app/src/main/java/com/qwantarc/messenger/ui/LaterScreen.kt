package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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

/**
 * The messages that wait for their time, in all chats but locked ones. In
 * their chat they're at its end (WaitingBubble.kt).
 */
@Composable
internal fun LaterPage(state: UiState, model: AppViewModel, back: String, onBack: () -> Unit) {
    val t = tones()
    val change = rememberWaitingChange(model)
    var waiting by remember { mutableStateOf<List<LaterMessage>?>(null) }
    // Again as chats change, which one that goes out does, and as time passes.
    val now = everyMinute()
    LaunchedEffect(state.conversations, change.made, now) { model.laterMessages(null)?.let { waiting = it } }

    BackHandler(onBack = onBack)
    KitPage("Messages to send later", onBack, back) {
        val list = waiting
        list?.forEach { message -> LaterCard(message, state.conversations.firstOrNull { it.id == message.conversationId }?.let(state.profiles::nameOf), change) }
        if (list != null && list.isEmpty()) {
            Text(
                "Nothing waits to go out. Hold the send button to pick a time for a message.",
                fontSize = 14.5.sp, color = t.secondary, textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 40.dp),
            )
        }
        if (state.conversations.any { it.locked && it.later > 0u }) {
            KitFoot("Some wait in a locked chat too. Open the chat to see them.")
        }
        if (!list.isNullOrEmpty()) {
            KitFoot("One of your devices has to be on at the time, and online. If none was, the message waits for your OK.")
        }
    }
    ChangesWaiting(change)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LaterCard(message: LaterMessage, /** Whose chat it's for. */ chat: String?, change: WaitingChange) {
    val t = tones()
    KitPanel {
        if (chat != null) Text("To $chat", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        message.replyTo?.let { QuotedReply(it, t.text, ground = t.text.copy(alpha = 0.06f)) }
        LaterWords(message, t.text)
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
        message.problem?.let { Line(Glyphs.Warning, it.words(), t.danger) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            change.ways(message).forEachIndexed { index, way ->
                SmallButton(way.title, filled = index == 0 && message.canSend, color = if (way.danger) t.danger else null, onClick = way.action)
            }
        }
    }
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
