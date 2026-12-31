package com.qwantarc.messenger.ui

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.CallEndReason
import com.qwantarc.messenger.core.CallInfo
import com.qwantarc.messenger.core.MessageInfo
import com.qwantarc.messenger.core.MessagePerson
import com.qwantarc.messenger.core.MessageStatus
import com.qwantarc.messenger.core.MessageView
import kotlinx.coroutines.delay

// What became of a message, and what a call was. The iPhone and Mac app has
// the same (InfoSheets.swift).

/** Opens what there is to know about a message, or the call a note is about. */
internal class InfoActions(val message: (MessageView) -> Unit, val call: (String) -> Unit)

@Composable
internal fun rememberInfoActions(model: AppViewModel, conversationId: String, isGroup: Boolean): InfoActions {
    var message by remember(conversationId) { mutableStateOf<MessageView?>(null) }
    var call by remember(conversationId) { mutableStateOf<String?>(null) }
    message?.let { MessageInfoSheet(it, conversationId, isGroup, model) { message = null } }
    call?.let { CallInfoSheet(it, model) { call = null } }
    return remember(conversationId) { InfoActions(message = { message = it }, call = { call = it }) }
}

/** Read again while it's open: word of who has it comes in meanwhile. */
@Composable
private fun <T> asItIs(key: String, read: suspend () -> T?): T? {
    var value by remember(key) { mutableStateOf<T?>(null) }
    LaunchedEffect(key) {
        while (true) {
            read()?.let { value = it }
            delay(2_000)
        }
    }
    return value
}

@Composable
private fun MessageInfoSheet(message: MessageView, conversationId: String, isGroup: Boolean, model: AppViewModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val info = asItIs(message.id) { model.messageInfo(conversationId, message.id) }
    BottomSheet("Message info", "Done", onDismiss) {
        InfoColumn {
            if (info == null) return@InfoColumn
            KitCard {
                val waits = message.status == MessageStatus.SENDING || message.status == MessageStatus.FAILED
                InfoRow("Sent", if (waits) "Not yet" else dayAndTime(info.sentAtMs))
                info.receivedAtMs?.let { InfoRow("Received", dayAndTime(it)) }
                // In a chat with one person their name needs no saying.
                if (message.outgoing && !isGroup) info.people.firstOrNull()?.let { them ->
                    InfoRow("Delivered", (them.deliveredAtMs ?: them.readAtMs)?.let { dayAndTime(it) } ?: "No word yet")
                    InfoRow("Read", them.readAtMs?.let { dayAndTime(it) } ?: "No word yet")
                }
                info.editedAtMs?.let { InfoRow("Edited", dayAndTime(it)) }
                message.disappearsAtMs?.let { InfoRow("Disappears", dayAndTime(it)) }
                val size = message.attachments.sumOf { it.size.toLong() }
                if (size > 0) InfoRow(if (message.attachments.size == 1) "File size" else "Size of files", Formatter.formatShortFileSize(context, size))
            }
            if (message.outgoing) {
                if (isGroup) WhoHasIt(info)
                aboutReceipts(info)?.let { KitFoot(it) }
            }
        }
    }
}

@Composable
private fun WhoHasIt(info: MessageInfo) {
    val (read, unread) = info.people.partition { it.readAtMs != null }
    val (delivered, unsaid) = unread.partition { it.deliveredAtMs != null }
    People("Read by", read) { it.readAtMs }
    People("Delivered to", delivered) { it.deliveredAtMs }
    People("No word yet", unsaid) { null }
}

@Composable
private fun People(label: String, people: List<MessagePerson>, at: (MessagePerson) -> Long?) {
    if (people.isEmpty()) return
    KitLabel(label, people.size.toString())
    KitCard { people.forEach { PersonRow(it.username, at(it)) } }
}

private fun aboutReceipts(info: MessageInfo): String? = when {
    !info.receiptsOn -> "Your read receipts are off, so you don't see who has your messages or read them. Turn them on under You, Privacy. It goes both ways."
    info.people.isEmpty() -> "Who has a message is noted once it's sent. For older ones it wasn't."
    info.people.none { it.deliveredAtMs == null && it.readAtMs == null } -> null
    else -> "There's no word from people whose read receipts are off, or whose app is older. They may have it all the same."
}

@Composable
private fun CallInfoSheet(callId: String, model: AppViewModel, onDismiss: () -> Unit) {
    val info = asItIs(callId) { model.callInfo(callId) }
    val profiles = LocalProfiles.current
    BottomSheet(if (info?.video == true) "Video call info" else "Call info", "Done", onDismiss) {
        InfoColumn {
            if (info == null) return@InfoColumn
            KitCard {
                InfoRow(if (info.isGroup) "Started by" else "Called by", if (info.outgoing) "You" else profiles.nameOf(info.startedBy))
                InfoRow("Started", dayAndTime(info.startedAtMs))
                info.answeredAtMs?.let { InfoRow(if (info.isGroup) "You joined" else "Answered", dayAndTime(it)) }
                info.endedAtMs?.let { InfoRow("Ended", dayAndTime(it)) }
                info.lasted?.let { InfoRow("Lasted", it) }
                info.outcome?.let { InfoRow("What happened", it) }
            }
            if (info.people.isNotEmpty()) {
                KitLabel("Who joined", info.people.size.toString())
                KitCard { info.people.forEach { PersonRow(it.username, it.joinedAtMs) } }
            }
        }
    }
}

/** "12 min 4 s". A group's call lasts from its start, one with a person from the answer. */
private val CallInfo.lasted: String?
    get() {
        val from = (if (isGroup) startedAtMs else answeredAtMs) ?: return null
        val seconds = ((endedAtMs ?: return null) - from).coerceAtLeast(0) / 1000
        val (h, m, s) = Triple(seconds / 3600, seconds / 60 % 60, seconds % 60)
        return when {
            h > 0 -> "$h h $m min"
            m > 0 -> "$m min $s s"
            else -> "$s s"
        }
    }

/** Why there was no call, or why it broke off. Null if there's nothing to add. */
private val CallInfo.outcome: String?
    get() = when {
        endedAtMs == null -> "It's still going"
        endReason == CallEndReason.FAILED -> "It broke off"
        isGroup || answeredAtMs != null -> null
        endReason == CallEndReason.DECLINED -> if (outgoing) "They declined" else "You declined"
        endReason == CallEndReason.BUSY -> "They were on another call"
        else -> if (outgoing) "No answer" else "You missed it"
    }

@Composable
private fun InfoColumn(content: @Composable () -> Unit) {
    Column(
        // A little to look at from the start, so it doesn't jump open.
        Modifier.fillMaxWidth().heightIn(min = 120.dp).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) { content() }
}

@Composable
private fun InfoRow(label: String, value: String) = KitRow(label) { KitValueText(value) }

@Composable
private fun PersonRow(username: String, atMs: Long?) {
    val t = tones()
    val me = username == LocalMyName.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Avatar(username, size = 34)
        Text(
            if (me) "You" else LocalProfiles.current.nameOf(username), color = t.text, fontSize = 16.sp, maxLines = 1,
            overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
        )
        if (atMs != null) KitValueText(dayAndTime(atMs))
    }
}
