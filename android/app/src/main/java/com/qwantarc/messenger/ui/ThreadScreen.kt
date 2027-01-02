package com.qwantarc.messenger.ui

import android.app.Activity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import androidx.core.view.WindowCompat
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.SendWay
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.ReplyPreview
import com.qwantarc.messenger.core.ThreadSummary
import kotlinx.coroutines.launch

/**
 * A thread on its own: the message it hangs off, the replies under it, and a
 * box to reply in. Replies here stay out of the chat, unless they're sent to
 * it too.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ThreadScreen(state: UiState, model: AppViewModel) {
    val conversationId = state.openConversationId ?: return
    val rootId = state.openThread ?: return
    val conversation = state.openConversation
    val isGroup = conversation?.kind == ConversationKind.GROUP
    val canSend = conversation?.active == true && !conversation.leaving && !conversation.fellBehind
    val root = remember(state.threadMessages) { state.threadMessages.firstOrNull { it.id == rootId } }
    val replies = remember(state.threadMessages) { state.threadMessages.filter { it.id != rootId } }
    val writing = rememberDraft(model, conversationId, rootId)
    // The next reply shows in the chat too. Asked for each time.
    var alsoInChat by remember(rootId) { mutableStateOf(false) }
    val sending = rememberCoroutineScope()
    val polls = remember(conversationId) { model.pollActions(conversationId) }
    var editing by remember { mutableStateOf<MessageView?>(null) }
    var reactingTo by remember { mutableStateOf<MessageView?>(null) }
    var viewing by remember { mutableStateOf<MediaSelection?>(null) }
    val context = LocalContext.current
    val trayKey = model.trayKey(conversationId, rootId)
    val tray = model.tray(trayKey)
    val links = rememberLinkTyping()
    val appearance = LocalAppearance.current
    val listState = rememberLazyListState()
    StaysAtEnd(listState)

    /** How the next one goes, with what was asked for it. */
    fun way(silent: Boolean = false, atMs: Long? = null): SendWay = SendWay(silent, atMs, alsoInChat).also { alsoInChat = false }

    fun send(silent: Boolean = false) {
        val text = writing.text.trim()
        val files = tray.take()
        val preview = links.take(text)
        val way = way(silent)
        writing.text = ""
        if (files.isEmpty()) {
            if (text.isNotEmpty()) model.replyInThread(conversationId, rootId, text, preview, way)
        } else {
            model.sendMedia(conversationId, text, files, rootId, inThread = true, way)
        }
    }

    fun sendLater(atMs: Long) {
        val typed = writing.text
        val way = way(atMs = atMs)
        val preview = links.take(typed.trim())
        writing.text = ""
        sending.launch {
            val waits = model.sendLater(conversationId, typed.trim(), rootId, inThread = true, preview, way)
            if (!waits && writing.text.isEmpty()) {
                writing.text = typed
                alsoInChat = way.alsoInChat
            }
        }
    }

    val saving = rememberSaveActions(model, conversationId)
    val info = rememberInfoActions(model, conversationId, isGroup)
    // The first message and the line under it come before the replies.
    val found = rememberFound(state, model, listState) { id -> if (id == rootId && root != null) 0 else replies.indexOfFirst { it.id == id }.let { if (it < 0 || root == null) it else it + 2 } }

    // The replies that wait for their time are under those that are sent.
    val waiting = state.waiting.filter { it.threadRoot == rootId }
    val change = rememberWaitingChange(model)

    // It's dark at the bottom in light mode too, unlike at the top.
    val view = LocalView.current
    DisposableEffect(view) {
        val bars = (context as? Activity)?.window?.let { WindowCompat.getInsetsController(it, view) }
        val before = bars?.isAppearanceLightNavigationBars
        bars?.isAppearanceLightNavigationBars = false
        onDispose { if (before != null) bars.isAppearanceLightNavigationBars = before }
    }

    BackHandler { model.closeThread() }
    // Once it's read: what waits is known before.
    val end = if (state.threadMessages.isEmpty()) -1 else (if (root == null) 0 else 2) + replies.size + waiting.size - 1
    GoesToEnd(listState, end, state.focus != null, state.threadMessages.size, state.threadMessages.lastOrNull()?.id, waiting.size)

    Box(Modifier.fillMaxSize()) {
    HomeGround(Modifier.matchParentSize())
    Scaffold(
        containerColor = Color.Transparent,
        topBar = {
            CenterAlignedTopAppBar(
                colors = TopAppBarDefaults.centerAlignedTopAppBarColors(containerColor = Color.Transparent),
                title = {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        Text("Thread", fontWeight = FontWeight.SemiBold)
                        conversation?.let {
                            Text(LocalProfiles.current.nameOf(it), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                },
                navigationIcon = { RoundBarButton(model::closeThread, "Back", Glyphs.Back) },
            )
        },
    ) { padding ->
        // On a dark sheet, down to the very bottom.
        Box(
            Modifier
                .padding(top = padding.calculateTopPadding() + 6.dp)
                .fillMaxSize()
                .clip(RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)),
        ) {
        CompositionLocalProvider(LocalForceDark provides true) {
        MessengerTheme(appearance, systemBars = false) {
        Column(Modifier.fillMaxSize().background(sheetColor()).imePadding().navigationBarsPadding()) {
            val liveTouch = rememberLiveTouch()
            Box(Modifier.weight(1f).fillMaxWidth().liveTouch(liveTouch)) {
                PaperBackground(
                    appearance.paperFor(conversationId),
                    appearance.ink,
                    Modifier.matchParentSize(),
                    touch = liveTouch,
                    pulse = replies.lastOrNull()?.let { LivePulse(it.id, it.outgoing) },
                )
                // A tap beside the text box puts away what's under it, as in the chat.
                val focus = LocalFocusManager.current
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize().pointerInput(tray) {
                        detectTapGestures {
                            focus.clearFocus()
                            tray.close()
                        }
                    },
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                ) {
                    if (root != null) {
                        item(key = root.id) {
                            MessageRow(
                                message = root,
                                conversationId = conversationId,
                                isGroup = isGroup,
                                run = MessageRun(first = true, last = true),
                                fetching = state.fetchingFor(root),
                                onReact = { emoji -> model.react(conversationId, root.id, emoji) },
                                onMoreReactions = { reactingTo = root },
                                onEdit = { editing = root },
                                onDelete = { model.delete(conversationId, root.id) },
                                onOpenAttachment = { attachment ->
                                    openAttachment(context, attachment, root, conversationId) { viewing = it }
                                },
                                onDownload = { ref -> model.download(ref, first = true) },
                                polls = polls,
                                saving = saving,
                                info = info,
                            )
                        }
                        item(key = "replies") {
                            Row(
                                Modifier.fillMaxWidth().padding(vertical = 12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Text(
                                    if (replies.size == 1) "1 reply" else "${replies.size} replies",
                                    style = MaterialTheme.typography.labelMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                HorizontalDivider(Modifier.weight(1f))
                            }
                        }
                    }
                    itemsIndexed(replies, key = { _, message -> message.id }) { index, reply ->
                        val lit = reply.id == found.id
                        // Over the ones beside it, which its ring reaches over.
                        Box(Modifier.zIndex(if (lit) 1f else 0f)) {
                        MessageRow(
                            message = reply,
                            conversationId = conversationId,
                            isGroup = isGroup,
                            run = runAt(replies, index),
                            fetching = state.fetchingFor(reply),
                            onReact = { emoji -> model.react(conversationId, reply.id, emoji) },
                            onMoreReactions = { reactingTo = reply },
                            onEdit = { editing = reply },
                            onDelete = { model.delete(conversationId, reply.id) },
                            onOpenAttachment = { attachment ->
                                openAttachment(context, attachment, reply, conversationId) { viewing = it }
                            },
                            onDownload = { ref -> model.download(ref, first = true) },
                            polls = polls,
                            saving = saving,
                            info = info,
                            lit = lit,
                            onLitOut = { found.id = null },
                        )
                        }
                    }
                    items(waiting, key = { it.row }) { WaitingBubble(it, change, inThread = true) }
                }
                BackDown(listState) { if (end >= 0) sending.launch { listState.animateScrollToItem(end) } }
            }
            if (alsoInChat) AlsoInChatBar { alsoInChat = false }
            Apart {
                MessageComposer(
                    draft = writing.text,
                    onDraftChange = { writing.text = it },
                    placeholder = if (canSend) "Reply in thread" else "You can't reply here",
                    enabled = canSend,
                    onSend = { send() },
                    more = SendMenu(
                        silently = { send(silent = true) },
                        later = if (conversation?.vanishMode == true || tray.items.isNotEmpty()) null else ::sendLater,
                        alsoInChat = alsoInChat,
                        onAlsoInChat = { alsoInChat = it },
                    ),
                    tray = tray,
                    onVoiceNote = { note -> model.sendVoiceNote(conversationId, note, rootId, inThread = true, way()) },
                    whoIsHere = if (isGroup) ({ model.mentionable(conversationId, thread = true) }) else null,
                    links = links,
                    readLink = if (state.linkPreviews) model::readLink else null,
                )
            }
        }
        HoldsWaiting(change, waiting, inThread = true)
        }
        }
        }
    }
    ComposerMediaSheet(tray, onPoll = if (canSend) ({ poll -> model.sendPoll(conversationId, poll, rootId, inThread = true, way()) }) else null)
    Apart { ComposerTimeCard(tray, canPick = canSend && writing.text.isNotBlank(), onPick = ::sendLater) }
    CompositionLocalProvider(LocalForceDark provides true) { SendChoicesMenu(tray.choices) }
    }

    editing?.let { message ->
        var text by remember(message.id) { mutableStateOf(message.text) }
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text("Edit message") },
            text = { OutlinedTextField(value = text, onValueChange = { text = it }) },
            confirmButton = {
                TextButton(enabled = text.isNotBlank(), onClick = {
                    model.edit(conversationId, message.id, text.trim())
                    editing = null
                }) { Text("Save") }
            },
            dismissButton = { TextButton(onClick = { editing = null }) { Text("Cancel") } },
        )
    }
    reactingTo?.let { message ->
        EmojiPickerSheet(onPick = { emoji -> model.react(conversationId, message.id, emoji) }, onDismiss = { reactingTo = null })
    }
    viewing?.let { selection ->
        MediaViewer(selection, state, onDownload = { model.download(it, first = true) }, onDismiss = { viewing = null })
    }
}

/**
 * What a message answers, quoted over it. Of a reply that shows in the chat
 * too, it says so, and a tap opens the thread ([openThread], null in the
 * thread itself).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun Quote(message: MessageView, color: Color, openThread: (() -> Unit)?, onLongPress: () -> Unit, modifier: Modifier = Modifier) {
    val reply = message.replyTo
    val open = openThread.takeIf { message.alsoInChat }
    if (reply == null && open == null) return
    Column(
        modifier.fillMaxWidth()
            .then(if (open == null) Modifier else Modifier.combinedClickable(onClickLabel = "Open the thread", onLongClick = onLongPress, onClick = open)),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (open != null) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Glyphs.Thread, contentDescription = null, tint = color.copy(alpha = 0.8f), modifier = Modifier.size(13.dp))
                Text("Replied in a thread", color = color.copy(alpha = 0.8f), fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            }
        }
        if (reply != null) QuotedReply(reply, color)
    }
}

/** Who wrote what a message answers, and how it starts. */
@Composable
internal fun QuotedReply(reply: ReplyPreview, color: Color, ground: Color = Color.Black.copy(alpha = 0.08f)) {
    Column(Modifier.fillMaxWidth().background(ground, RoundedCornerShape(8.dp)).padding(6.dp)) {
        Text(LocalProfiles.current.nameOf(reply.sender), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = color)
        Text(reply.text, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis, color = color)
    }
}

/** Under a message with a thread: who replied, how many, and what's new. */
@Composable
fun ThreadSummaryChip(thread: ThreadSummary, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val accent = Palette.Marigold
    val sheet = sheetColor()
    val profiles = LocalProfiles.current
    val replies = if (thread.replyCount == 1u) "1 reply" else "${thread.replyCount} replies"
    val new = if (thread.unreadCount > 0u) ", ${thread.unreadCount} new" else ""
    Row(
        modifier
            .clip(CircleShape)
            .border(1.5.dp, accent, CircleShape)
            .clickable(onClick = onOpen)
            .heightIn(min = 34.dp)
            .padding(horizontal = 12.dp, vertical = 6.dp)
            .clearAndSetSemantics {
                contentDescription = "Thread: $replies$new, from ${thread.participants.joinToString(", ") { profiles.nameOf(it) }}"
                role = Role.Button
            },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box {
            thread.participants.reversed().forEachIndexed { index, name ->
                Box(
                    Modifier
                        .offset(x = (index * 14).dp)
                        .size(20.dp)
                        .border(1.5.dp, sheet, CircleShape),
                ) {
                    Avatar(name, size = 20)
                }
            }
            // Room for the overlapping avatars.
            Box(Modifier.size(width = (20 + (thread.participants.size - 1).coerceAtLeast(0) * 14).dp, height = 20.dp))
        }
        Text(replies, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = accent)
        if (thread.unreadCount > 0u) {
            Box(Modifier.size(6.dp).background(accent, CircleShape))
            Text("${thread.unreadCount} new", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = accent)
        } else {
            Text(shortTime(thread.lastReplyAtMs, LocalToday.current), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
