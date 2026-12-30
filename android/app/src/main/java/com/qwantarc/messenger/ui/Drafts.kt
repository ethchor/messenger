package com.qwantarc.messenger.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.ReplyPreview
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

/** What's being written in a chat or a thread, and the message it answers. */
@Stable
internal class DraftBox(private val model: AppViewModel, private val conversationId: String, private val thread: String?) {
    var text by mutableStateOf("")
    var replyTo by mutableStateOf<ReplyPreview?>(null)

    /** What was left here has been looked up. Until then an empty box says nothing about it. */
    private var isRead = false

    /** What the core has. */
    private var kept: Pair<String, String?> = "" to null

    suspend fun read() {
        val left = model.draft(conversationId, thread)
        if (left != null) {
            kept = left.text to left.replyTo?.id
            // Not over what was typed in the meantime.
            if (text.isEmpty() && replyTo == null) {
                text = left.text
                replyTo = left.replyTo
            }
        }
        isRead = true
    }

    fun keep() {
        val now = text to replyTo?.id
        if (now == kept || (!isRead && text.isBlank())) return
        kept = now
        model.keepDraft(conversationId, thread, text, replyTo?.id)
    }
}

/** What was left in the box of a chat, or of a [thread] in it. It's kept as it's typed. */
@Composable
internal fun rememberDraft(model: AppViewModel, conversationId: String, thread: String?): DraftBox {
    val box = remember(conversationId, thread) { DraftBox(model, conversationId, thread) }
    LaunchedEffect(box) {
        box.read()
        snapshotFlow { box.text to box.replyTo }.collectLatest { (text) ->
            // At a pause in the typing. Once it's sent, at once.
            if (text.isNotEmpty()) delay(500)
            box.keep()
        }
    }
    // Android may stop an app that isn't on screen.
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { box.keep() }
    DisposableEffect(box) { onDispose { box.keep() } }
    return box
}

/** The message as what another answers. */
internal val MessageView.asAnswered: ReplyPreview
    get() = ReplyPreview(id, sender, previewText)

/** The draft to show in the list. What's new in the chat comes first. */
internal val ConversationSummary.draftInList: String?
    get() = draft?.takeIf { active && !locked && unread == 0u }?.trim()?.replace(Regex("\\s+"), " ")
