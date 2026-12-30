package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.SavedMessage
import kotlinx.coroutines.launch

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
    WhenSheet(
        "Remind me", TimeFor.Reminding, picked = message.remindAtMs,
        onNone = if (message.remindAtMs == null) null else ({ onPick(null) }),
        onPick = { onPick(it) }, onDismiss = onDismiss,
    )
}

/**
 * The messages one saved, in one chat ([conversationId]) or in all of them,
 * those whose reminder has come first. A tap opens one where it was said.
 */
@Composable
internal fun SavedPage(state: UiState, model: AppViewModel, conversationId: String?, back: String, onBack: () -> Unit, onOpen: (Destination) -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    var saved by remember { mutableStateOf<List<SavedMessage>?>(null) }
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

    BackHandler(onBack = onBack)
    KitPage("Saved messages", onBack, back) {
        val list = saved
        list?.forEach { item ->
            val message = item.message
            SavedCard(
                message,
                chat = if (conversationId != null) null else state.conversations.firstOrNull { it.id == item.conversationId }?.let(state.profiles::nameOf),
                now = now,
                onOpen = { onOpen(Destination(item.conversationId, message.threadRoot.takeUnless { message.alsoInChat }, message = message.id)) },
                onRemind = { reminding = item },
                onDone = { change { model.unsave(message.id) } },
            )
        }
        if (list != null && list.isEmpty()) {
            Text(
                "Nothing saved. Hold a message and choose Save to find it here again.",
                fontSize = 14.5.sp, color = t.secondary, textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 40.dp),
            )
        }
        KitFoot(
            "Only you know what you saved. It's the same on all your devices." +
                // Only that there may be some: which chats have any is theirs to say.
                if (conversationId == null && state.conversations.any { it.locked }) " What you saved in a locked chat is in that chat's info." else "",
        )
    }

    reminding?.let { item ->
        RemindSheet(item.message, onPick = { at -> change { model.save(item.conversationId, item.message.id, at) } }) { reminding = null }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SavedCard(message: MessageView, chat: String?, now: Long, onOpen: () -> Unit, onRemind: () -> Unit, onDone: () -> Unit) {
    val t = tones()
    val profiles = LocalProfiles.current
    val at = message.remindAtMs
    val hasCome = at != null && at <= now
    KitPanel {
        Column(
            Modifier.fillMaxWidth().clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val who = if (message.outgoing) "You" else profiles.nameOf(message.sender)
                Text(
                    if (chat == null || chat == who) who else "$who · $chat",
                    fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                )
                Text(shortTime(message.sentAtMs), fontSize = 13.sp, color = t.secondary)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                message.attachments.firstOrNull { it.isVisual }?.let { Thumbnail(it, message.id, Modifier.size(52.dp)) }
                Text(message.poll?.let { "Poll: ${it.question}" } ?: message.previewText, fontSize = 15.5.sp, lineHeight = 21.sp, color = t.text, maxLines = 6, overflow = TextOverflow.Ellipsis)
            }
        }
        if (at != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                val color = if (hasCome) t.text else t.secondary
                Icon(Glyphs.Bell, contentDescription = null, tint = color, modifier = Modifier.size(14.dp))
                Text(if (hasCome) "Reminder from ${dayAndTimeWithin(at)}" else "Reminder ${dayAndTimeWithin(at)}", fontSize = 13.5.sp, fontWeight = if (hasCome) FontWeight.SemiBold else FontWeight.Normal, color = color)
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SmallButton(if (hasCome) "Done" else "Remove", filled = hasCome, onClick = onDone)
            SmallButton(
                when {
                    at == null -> "Remind me"
                    hasCome -> "Later"
                    else -> "Change reminder"
                },
                onClick = onRemind,
            )
        }
    }
}
