package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.material3.LocalContentColor
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.Animatable
import androidx.compose.ui.unit.IntSize
import com.qwantarc.messenger.core.ConversationSummary
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.ui.unit.sp
import androidx.compose.ui.draw.drawBehind
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.CompositionLocalProvider
import com.qwantarc.messenger.core.mutedForever
import androidx.compose.material3.Switch
import androidx.compose.material3.CenterAlignedTopAppBar
import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.AttachmentRef
import com.qwantarc.messenger.LocationSharingService
import com.qwantarc.messenger.SendWay
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.core.AttachmentKind
import com.qwantarc.messenger.core.AttachmentView
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.MemberView
import com.qwantarc.messenger.core.MessageStatus
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.SafetyNumber
import com.qwantarc.messenger.parseUsernames
import com.qwantarc.messenger.userMessage
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Calendar

internal val QuickReactions = listOf("👍", "❤️", "😂", "😮", "😢", "🙏")

/** How tall the last chat's header was. The next one's is as well, most likely: its messages are where they belong from the start. */
private var usualHeaderHeight = 0

/** A chat; dark all over while it's in vanish mode, as on Instagram. */
@Composable
fun ChatScreen(state: UiState, model: AppViewModel) {
    if (state.openConversation?.vanishMode == true) {
        CompositionLocalProvider(LocalForceDark provides true) {
            MessengerTheme(LocalAppearance.current) { ChatScreenContent(state, model) }
        }
    } else {
        ChatScreenContent(state, model)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChatScreenContent(state: UiState, model: AppViewModel) {
    val conversationId = state.openConversationId ?: return
    val conversation = state.openConversation
    val canSend = conversation?.active == true && !conversation.leaving && !conversation.fellBehind
    val inVanish = conversation?.vanishMode == true
    // Vanish mode is for 1:1 chats still going.
    val canVanish = canSend && conversation?.kind == ConversationKind.DIRECT && !conversation.blocked
    // How far a swipe up past the last message has gone, 0 to 1.
    var vanishPull by remember { mutableFloatStateOf(0f) }
    var vanishLift by remember { mutableFloatStateOf(0f) }
    val density = LocalDensity.current
    val view = LocalView.current
    val vanishScroll = remember(canVanish, inVanish, density, view) {
        val feel = VanishPullFeel(density, view)
        object : NestedScrollConnection {
            // A drag that scrolled the chat isn't a pull: the pull has to
            // start at the end, so flicking down to the last message and
            // carrying on doesn't turn it on by accident.
            var scrolled = false

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (source != NestedScrollSource.UserInput) return Offset.Zero
                if (consumed.y != 0f && feel.distance == 0f) scrolled = true
                if (!canVanish || scrolled) return Offset.Zero
                if (available.y < 0f || feel.distance > 0f) {
                    vanishPull = feel.pull(-available.y)
                    vanishLift = feel.lift
                    return Offset(0f, available.y)
                }
                return Offset.Zero
            }

            override suspend fun onPreFling(available: Velocity): Velocity {
                val armed = feel.armed
                scrolled = false
                feel.reset()
                vanishPull = 0f
                vanishLift = 0f
                if (armed) {
                    feel.latch()
                    model.setVanishMode(conversationId, !inVanish)
                    return available
                }
                return Velocity.Zero
            }
        }
    }
    val placeholder = when {
        conversation == null -> "Message"
        conversation.fellBehind -> "This device fell behind in this chat"
        conversation.leaving -> "Leaving this chat…"
        conversation.restored -> "From your backup"
        !conversation.active ->
            if (conversation.kind == ConversationKind.DIRECT) "This chat has ended" else "You're no longer in this group"
        else -> "Message"
    }
    val writing = rememberDraft(model, conversationId, thread = null)
    var forwarding by remember { mutableStateOf<MessageView?>(null) }
    var editing by remember { mutableStateOf<MessageView?>(null) }
    var reactingTo by remember { mutableStateOf<MessageView?>(null) }
    var showInfo by remember { mutableStateOf(false) }
    var viewing by remember { mutableStateOf<MediaSelection?>(null) }
    val context = LocalContext.current
    var sharingSheet by remember { mutableStateOf(false) }
    val trayKey = model.trayKey(conversationId, null)
    val tray = model.tray(trayKey)
    val links = rememberLinkTyping()
    val appearance = LocalAppearance.current
    val listState = rememberLazyListState()
    StaysAtEnd(listState)
    val typingNames = state.typing[conversationId].orEmpty()
    val online = state.online
    val callActions = LocalCallActions.current
    // Someone whose app takes no calls yet: the core says so when it's tried.
    val canCall = state.callsOffered && canSend && conversation != null && !conversation.blocked
    val callsElsewhere by Calls.elsewhere.collectAsStateWithLifecycle()
    val goingOn = callsElsewhere[conversationId]
    // Set to whether it's with video: a call that waits for a yes, since it
    // rings a whole group.
    var ringEveryone by remember { mutableStateOf<Boolean?>(null) }
    val onCall: ((Boolean) -> Unit)? = if (!canCall || callActions == null) null else { video ->
        if (conversation?.kind == ConversationKind.GROUP && goingOn == null) ringEveryone = video else callActions.call(conversationId, video)
    }
    val polls = remember(conversationId) { model.pollActions(conversationId) }
    var openedMoney by remember(conversationId) { mutableStateOf<com.qwantarc.messenger.core.MoneyView?>(null) }
    var addingExpense by remember(conversationId) { mutableStateOf(false) }
    var showsExpenses by remember(conversationId) { mutableStateOf(false) }
    val money = remember(conversationId) { model.moneyActions(conversationId) { openedMoney = it } }
    val saving = rememberSaveActions(model, conversationId)
    val info = rememberInfoActions(model, conversationId, conversation?.kind == ConversationKind.GROUP)
    // `@everyone` is a lot of people here: how many, while we ask.
    var notifyingAll by remember { mutableStateOf<Pair<Int, SendWay>?>(null) }
    var countingEveryone by remember { mutableStateOf(false) }
    val sending = rememberCoroutineScope()

    fun send(way: SendWay = SendWay()) {
        val text = writing.text.trim()
        if (way.atMs != null) {
            val typed = writing.text
            val answered = writing.replyTo
            val preview = links.take(text)
            writing.text = ""
            writing.replyTo = null
            sending.launch {
                val waits = model.sendLater(conversationId, text, answered?.id, inThread = false, preview, way)
                if (!waits && writing.text.isEmpty()) {
                    writing.text = typed
                    writing.replyTo = answered
                }
            }
            return
        }
        val files = tray.take()
        val preview = links.take(text)
        writing.text = ""
        val reply = writing.replyTo?.id
        writing.replyTo = null
        if (files.isEmpty()) {
            if (text.isNotEmpty()) model.send(conversationId, text, reply, preview, way)
        } else {
            model.sendMedia(conversationId, text, files, reply, inThread = false, way)
        }
    }

    /** Sends, after a question when `@everyone` is a lot of people. */
    fun askThenSend(way: SendWay = SendWay()) {
        // Without a sound, it notifies nobody.
        if (conversation?.kind != ConversationKind.GROUP || '@' !in writing.text || way.silent) return send(way)
        if (countingEveryone) return
        countingEveryone = true
        sending.launch {
            val people = model.everyoneToAskAbout(conversationId, writing.text)
            countingEveryone = false
            if (people != null) notifyingAll = people to way else send(way)
        }
    }

    BackHandler { model.closeConversation() }
    val found = rememberFound(state, model, listState) { id -> state.messages.indexOfFirst { it.id == id } }
    LooksFurther(state, model, listState)
    // What waits for its time is at the end of the chat, so not under messages from further up.
    val waiting = if (state.around?.moreAfter == true) emptyList() else state.waiting
    val change = rememberWaitingChange(model)
    val end = state.messages.size + waiting.size - 1
    // Not away from a message that's looked for, or looked at further up. Only
    // the last 500 are here: with a new one they're still that many.
    val last = state.messages.lastOrNull()?.id
    GoesToEnd(listState, end, state.focus != null || state.around != null, state.messages.size, last, waiting.size, state.around == null)
    LaunchedEffect(state.endWanted) {
        if (!state.endWanted) return@LaunchedEffect
        try {
            if (end >= 0) listState.animateScrollToItem(end)
        } finally {
            model.atEnd()
        }
    }
    // What waits can be late as time passes, without a word from the server.
    LaunchedEffect(waiting.isEmpty()) {
        while (waiting.isNotEmpty()) {
            delay(60_000)
            model.lookAtWaiting()
        }
    }
    // Typing indicators expire on their own; look again after a while.
    LaunchedEffect(conversationId, typingNames) {
        if (typingNames.isNotEmpty()) {
            delay(6_500)
            model.refreshTyping(conversationId)
        }
    }
    DisposableEffect(conversationId) {
        onDispose {
            model.setTyping(conversationId, false)
            // Seen vanish-mode messages go when the chat closes.
            model.closeChat(conversationId)
        }
    }
    // In vanish mode a screenshot is announced (Android 14 and later can tell).
    val activity = context as? android.app.Activity
    // No screenshots or screen recordings of a chat in vanish mode.
    DisposableEffect(inVanish, activity) {
        val window = activity?.window
        if (inVanish) window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { if (inVanish) window?.clearFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE) }
    }
    DisposableEffect(conversationId, inVanish, activity) {
        if (!inVanish || activity == null || android.os.Build.VERSION.SDK_INT < 34) return@DisposableEffect onDispose { }
        val callback = android.app.Activity.ScreenCaptureCallback { model.reportScreenshot(conversationId) }
        activity.registerScreenCaptureCallback(activity.mainExecutor, callback)
        onDispose { activity.unregisterScreenCaptureCallback(callback) }
    }

    // The bars' icons follow the chat, which goes up under them.
    val sheetDark = isDark()
    val barsView = androidx.compose.ui.platform.LocalView.current
    DisposableEffect(sheetDark, inVanish) {
        val window = activity?.window
        val bars = window?.let { androidx.core.view.WindowCompat.getInsetsController(it, barsView) }
        val status = bars?.isAppearanceLightStatusBars
        val nav = bars?.isAppearanceLightNavigationBars
        bars?.isAppearanceLightStatusBars = !sheetDark && !inVanish
        bars?.isAppearanceLightNavigationBars = !sheetDark && !inVanish
        onDispose {
            if (status != null) bars.isAppearanceLightStatusBars = status
            if (nav != null) bars.isAppearanceLightNavigationBars = nav
        }
    }
    // Light in light mode, dark in dark (and vanish) mode, with the chat's
    // paper. The messages go up under the header (HeaderBlur.kt).
    val sheet = if (inVanish) Palette.VanishSheet else chatSheetColor()
    var headerHeight by remember { mutableIntStateOf(usualHeaderHeight) }
    val underHeader = with(androidx.compose.ui.platform.LocalDensity.current) { headerHeight.toDp() }
    // Who's in the group, for the line under its name.
    var people by remember(conversationId) { mutableStateOf<String?>(null) }
    LaunchedEffect(conversationId, conversation?.memberCount) {
        if (conversation?.kind == ConversationKind.GROUP) people = model.people(conversationId)
    }
    val page = rememberPage()
    val header: @Composable () -> Unit = {
        Column(
            Modifier.fillMaxWidth()
                // 6 of the 16 under the header are its own.
                .headerBlur(page, sheet, below = 10.dp) { listState.moved }
                // With the status bar: the messages go up under that too.
                .onSizeChanged {
                    headerHeight = it.height
                    usualHeaderHeight = it.height
                }
                .statusBarsPadding(),
        ) {
            ChatHeader(conversation, people, typing = typingNames.isNotEmpty(), online = state.online, onBack = model::closeConversation, onCall = onCall) { showInfo = true }
            androidx.compose.animation.AnimatedVisibility(goingOn != null && state.callsOffered) {
                // What it showed last, while it folds away.
                var last by remember { mutableStateOf(goingOn) }
                if (goingOn != null) last = goingOn
                last?.let { call -> GoingOn(call) { callActions?.call(conversationId, call.video) } }
            }
            androidx.compose.animation.AnimatedVisibility(!state.online) {
                Row(
                    Modifier.padding(start = 14.dp, end = 14.dp, bottom = 4.dp).fillMaxWidth().height(40.dp).clip(CircleShape).background(Color(0xFFFFE3A3)),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Glyphs.Warning, contentDescription = null, tint = Color(0xFF5A3E00), modifier = Modifier.size(15.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("No connection. Messages send when you're back", fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, color = Color(0xFF5A3E00))
                }
            }
            if (!inVanish) ChatOwes(conversationId, model) { showsExpenses = true }
            if (inVanish) VanishBanner { model.setVanishMode(conversationId, false) }
        }
    }
    Box(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalForceDark provides inVanish) {
        MessengerTheme(appearance, systemBars = false) {
        CompositionLocalProvider(LocalOnline provides state.online) {
            Column(Modifier.fillMaxSize().keptAs(page).background(sheet).imePadding().navigationBarsPadding()) {
            val liveTouch = rememberLiveTouch()
            Box(Modifier.weight(1f).fillMaxWidth().liveTouch(liveTouch).nestedScroll(vanishScroll)) {
                if (!inVanish) {
                    PaperBackground(
                        appearance.paperFor(conversationId),
                        appearance.ink,
                        Modifier.matchParentSize(),
                        touch = liveTouch,
                        pulse = state.messages.lastOrNull()?.let { LivePulse(it.id, it.outgoing) },
                        background = chatSheetColor(),
                    )
                }
                if (vanishPull > 0f) {
                    // Rises with the finger, then resists.
                    VanishPullHint(vanishPull, turningOn = !inVanish, Modifier.align(Alignment.BottomCenter).padding(bottom = 10.dp).graphicsLayer { translationY = -vanishLift })
                }
                if (state.messagesRead && state.messages.isEmpty() && waiting.isEmpty() && conversation?.active == true) {
                    Column(Modifier.fillMaxSize().padding(top = underHeader), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                        Box(Modifier.size(140.dp, 101.dp)) {
                            ShapeSticker(ShapeKind.Bubble, Modifier.align(Alignment.BottomStart).offset(x = 11.dp), size = 101.dp, delayMs = 20)
                            ShapeSticker(ShapeKind.Heart, Modifier.align(Alignment.TopEnd).offset(x = (-6).dp, y = 3.dp), size = 42.dp, delayMs = 220)
                            ShapeSticker(ShapeKind.Sparkle, Modifier.offset(y = 6.dp), size = 22.dp, delayMs = 340, phase = -1f)
                        }
                        Text("Nothing here yet. Go on, break the ice.", fontSize = 14.5.sp, color = tones().text.copy(alpha = 0.75f), modifier = Modifier.padding(top = 14.dp))
                        Text(
                            if (conversation.kind == ConversationKind.DIRECT) "Only you and ${state.profiles.nameOf(conversation)} can read what's sent here."
                            else "Only the people in ${conversation.title} can read what's sent here.",
                            fontSize = 12.5.sp, color = tones().secondary, textAlign = TextAlign.Center,
                            modifier = Modifier.padding(top = 14.dp, start = 30.dp, end = 30.dp),
                        )
                    }
                }
                val fold = remember(state.messages) { VanishFold(state.messages) }
                // A tap on the chat (not in the field), or a drag down it, puts
                // the keyboard away.
                val focusManager = androidx.compose.ui.platform.LocalFocusManager.current
                val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
                val keyboardAway = remember(focusManager, keyboard) {
                    object : NestedScrollConnection {
                        override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                            if (source == NestedScrollSource.UserInput && available.y > 4f) {
                                keyboard?.hide()
                                focusManager.clearFocus()
                            }
                            return Offset.Zero
                        }
                    }
                }
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize()
                        .nestedScroll(keyboardAway)
                        .pointerInput(Unit) {
                            detectTapGestures { keyboard?.hide(); focusManager.clearFocus(); tray.close() }
                        },
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(start = 12.dp, end = 12.dp, top = underHeader + 14.dp, bottom = 8.dp),
                    // A few messages are down by the text box.
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    itemsIndexed(state.messages, key = { _, message -> message.id }) { index, message ->
                        val note = fold.notes[message.id]
                        // Vanish mode on and off: of a run of these notes
                        // only the newest shows.
                        if (note != null) {
                            if (!note.folded) NotePill(message.text)
                            return@itemsIndexed
                        }
                        val lit = message.id == found.id
                        // Over the ones beside it, which its ring reaches over.
                        Box(Modifier.zIndex(if (lit) 1f else 0f)) {
                        MessageRow(
                            message = message,
                            conversationId = conversationId,
                            isGroup = conversation?.kind == ConversationKind.GROUP,
                            run = runAt(state.messages, index),
                            fetching = state.fetchingFor(message),
                            onReact = { emoji -> model.react(conversationId, message.id, emoji) },
                            onMoreReactions = { reactingTo = message },
                            onEdit = { editing = message },
                            onDelete = { model.delete(conversationId, message.id) },
                            onOpenAttachment = { attachment ->
                                openAttachment(context, attachment, message, conversationId) { viewing = it }
                            },
                            onDownload = { ref -> model.download(ref, first = true) },
                            onReply = { writing.replyTo = message.asAnswered },
                            // Of a reply that shows here too, the thread it's in.
                            onReplyInThread = { model.openThread(message.threadRoot ?: message.id) },
                            onOpenThread = { model.openThread(message.threadRoot ?: message.id) },
                            onForward = { forwarding = message },
                            onRetry = { model.retrySending(); model.showToast(if (online) "Sending" else "It’ll go as soon as you’re online") },
                            polls = polls,
                            money = money,
                            saving = saving,
                            info = info,
                            lit = lit,
                            onLitOut = { found.id = null },
                        )
                        }
                    }
                    items(waiting, key = { it.row }) { WaitingBubble(it, change) }
                }
                BackDown(listState, always = state.around != null) {
                    if (state.around != null) model.showLatest() else sending.launch { listState.goToEnd(end) }
                }
            }
            if (conversation?.kind == ConversationKind.DIRECT && conversation.active && !conversation.blocked) WritingToThem(conversation.title)
            writing.replyTo?.let { reply ->
                Row(
                    Modifier
                        .padding(start = 10.dp, end = 10.dp, top = 6.dp)
                        .fillMaxWidth()
                        .background(incomingBubble(isDark()), RoundedCornerShape(18.dp))
                        .padding(start = 12.dp, top = 2.dp, bottom = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Glyphs.Reply, contentDescription = null, tint = Palette.Marigold, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            "Replying to ${if (reply.sender == state.account?.username) "yourself" else state.profiles.nameOf(reply.sender)}",
                            style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.Bold,
                            color = Palette.Marigold,
                        )
                        Text(reply.text, style = MaterialTheme.typography.bodySmall, maxLines = 1, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    IconButton(onClick = { writing.replyTo = null }) { Icon(Glyphs.Close, contentDescription = "Cancel reply") }
                }
            }
            AnimatedVisibility(visible = typingNames.isNotEmpty()) {
                TypingIndicator(
                    names = typingNames.map { state.profiles.nameOf(it) },
                    isGroup = conversation?.kind == ConversationKind.GROUP,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                )
            }
            // Someone you blocked: no sending until you unblock them.
            if (conversation?.kind == ConversationKind.DIRECT && conversation.blocked) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("You blocked ${state.profiles.nameOf(conversation)}.", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                    TextButton(onClick = { model.setBlocked(conversation.title, false) }) { Text("Unblock") }
                }
            } else if (conversation?.fellBehind == true || conversation?.restored == true) {
                FellBehindCard(direct = conversation.kind == ConversationKind.DIRECT, comesBack = conversation.comesBack, restored = conversation.restored) {
                    model.startOver(conversationId)
                }
            } else {
            Apart {
                MessageComposer(
                    draft = writing.text,
                    onDraftChange = {
                        writing.text = it
                        model.setTyping(conversationId, it.isNotBlank())
                    },
                    placeholder = placeholder,
                    enabled = canSend,
                    onSend = { askThenSend() },
                    more = SendMenu(
                        silently = { askThenSend(SendWay(silent = true)) },
                        later = if (inVanish || tray.items.isNotEmpty()) null else ({ askThenSend(SendWay(atMs = it)) }),
                    ),
                    tray = tray,
                    onVoiceNote = { note ->
                        val reply = writing.replyTo?.id
                        writing.replyTo = null
                        model.sendVoiceNote(conversationId, note, reply, inThread = false)
                    },
                    whoIsHere = if (conversation?.kind == ConversationKind.GROUP) ({ model.mentionable(conversationId) }) else null,
                    links = links,
                    readLink = if (state.linkPreviews) model::readLink else null,
                )
            }
            if (sharingSheet) LiveLocationSheet(conversationId, state, model) { sharingSheet = false }
            }
            }
            header()
            HoldsWaiting(change, waiting)
        }
        }
        }
        val open = conversation?.active == true && !conversation.leaving
        ComposerMediaSheet(
            tray,
            onLocation = if (open) ({ sharingSheet = true }) else null,
            onPoll = if (open) ({ poll ->
                val reply = writing.replyTo?.id
                writing.replyTo = null
                model.sendPoll(conversationId, poll, reply, inThread = false)
            }) else null,
            onExpense = if (conversation?.takesExpenses == true) ({ addingExpense = true }) else null,
        )
        Apart { ComposerTimeCard(tray, canPick = canSend && writing.text.isNotBlank()) { askThenSend(SendWay(atMs = it)) } }
        CompositionLocalProvider(LocalForceDark provides inVanish) { SendChoicesMenu(tray.choices) }
    }

    if (addingExpense) ExpenseForm(conversationId, state, model, onDone = { tray.panel = null }) { addingExpense = false }
    openedMoney?.let { MoneySheet(it, conversationId, state, model) { openedMoney = null } }
    if (showsExpenses) ChatExpensesSheet(conversationId, "Expenses", state, model) { showsExpenses = false }

    notifyingAll?.let { (people, way) -> NotifyAllDialog(people, onSend = { send(way) }) { notifyingAll = null } }

    forwarding?.let { message ->
        ForwardSheet(conversationId, message, state, model) { forwarding = null }
    }

    reactingTo?.let { message ->
        EmojiPickerSheet(onPick = { emoji -> model.react(conversationId, message.id, emoji) }, onDismiss = { reactingTo = null })
    }

    viewing?.let { selection ->
        MediaViewer(selection, state, onDownload = { model.download(it, first = true) }, onDismiss = { viewing = null }, model = model, onReply = { writing.replyTo = it.asAnswered })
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

    ringEveryone?.let { video ->
        AlertDialog(
            onDismissRequest = { ringEveryone = null },
            title = { Text("Call everyone in ${conversation?.title ?: "this group"}?") },
            text = { Text("It rings for everyone who hasn't muted the group.") },
            confirmButton = {
                TextButton(onClick = {
                    ringEveryone = null
                    callActions?.call(conversationId, video)
                }) { Text(if (video) "Video call" else "Call") }
            },
            dismissButton = { TextButton(onClick = { ringEveryone = null }) { Text("Cancel") } },
        )
    }

    if (showInfo) {
        InfoDialog(conversationId, state, model) { showInfo = false }
    }
}

/** Where a message sits among consecutive messages from the same person. */
internal data class MessageRun(val first: Boolean, val last: Boolean)

internal fun runAt(messages: List<MessageView>, index: Int): MessageRun {
    fun same(a: MessageView, b: MessageView) = !a.system && !b.system && a.outgoing == b.outgoing && a.sender == b.sender
    val message = messages[index]
    val previous = messages.getOrNull(index - 1)
    val next = messages.getOrNull(index + 1)
    return MessageRun(first = previous == null || !same(previous, message), last = next == null || !same(message, next))
}

/**
 * One message, with its reactions and, if it has one, its thread. [onReply]
 * quotes it in the chat's composer and [onOpenThread] opens its thread;
 * both are null inside a thread. The one that was just come to is [lit].
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun MessageRow(
    message: MessageView,
    conversationId: String,
    isGroup: Boolean,
    run: MessageRun,
    fetching: Set<AttachmentRef>,
    onReact: (String?) -> Unit,
    onMoreReactions: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
    onOpenAttachment: (AttachmentView) -> Unit,
    onDownload: (AttachmentRef) -> Unit,
    onReply: (() -> Unit)? = null,
    onReplyInThread: (() -> Unit)? = null,
    onOpenThread: (() -> Unit)? = null,
    onForward: (() -> Unit)? = null,
    onRetry: (() -> Unit)? = null,
    polls: PollActions? = null,
    money: MoneyActions? = null,
    saving: SaveActions? = null,
    info: InfoActions? = null,
    lit: Boolean = false,
    onLitOut: () -> Unit = {},
) {
    if (message.system) {
        val call = message.call
        NotePill(message.text, onClick = if (call != null && info != null) ({ info.call(call) }) else null)
        return
    }
    val poll = message.poll
    // An expense or a payment, which has the time beside what's ours of it.
    val paid = message.money.takeUnless { message.deleted }
    var menuOpen by remember { mutableStateOf(false) }
    var closingPoll by remember { mutableStateOf(false) }
    if (closingPoll) ClosePollDialog(onClose = { polls?.close?.invoke(message) }) { closingPoll = false }
    var retrying by remember { mutableStateOf(false) }
    if (retrying) {
        RetrySheet(
            onRetry = { retrying = false; onRetry?.invoke() },
            onDelete = { retrying = false; onDelete() },
        ) { retrying = false }
    }
    val clipboard = LocalClipboardManager.current
    val openLink = LocalOpenLink.current
    val showToast = LocalShowToast.current
    val report = LocalReport.current
    val context = LocalContext.current
    val pressed = remember { PressedLink() }
    val holdLink = LocalHoldLink.current
    val mine = message.reactions.firstOrNull { it.mine }?.emoji
    val profiles = LocalProfiles.current
    val dark = isDark()
    val ink = LocalAppearance.current.ink
    val bubbleColor = when {
        message.deleted -> chatSheetColor()
        message.outgoing -> ink.bubble(dark)
        else -> incomingBubble(dark)
    }
    val textColor = when {
        message.deleted -> tones().secondary
        message.outgoing -> ink.onBubble
        else -> tones().text
    }
    val showsSender = isGroup && !message.outgoing
    // Rounded all round; the corner by the tail stays tight, and so does
    // the top one where it joins the bubble before.
    val big = 22.dp
    val small = 8.dp
    val top = if (run.first) big else small
    fun corners(least: Dp) = if (message.outgoing) {
        RoundedCornerShape(topStart = big, topEnd = maxOf(top, least), bottomEnd = maxOf(small, least), bottomStart = big)
    } else {
        RoundedCornerShape(topStart = maxOf(top, least), topEnd = big, bottomEnd = big, bottomStart = maxOf(small, least))
    }
    val shape = corners(0.dp)

    // Swipe a bubble right to reply: an arrow grows, and past the line it
    // ticks and quotes the message on release.
    val swipe = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val density = LocalDensity.current
    val replyAt = with(density) { 56.dp.toPx() }
    var hearts by remember { mutableStateOf(0) }
    Box(Modifier.fillMaxWidth()) {
    if (swipe.value > 0f) {
        val p = (swipe.value / replyAt).coerceIn(0f, 1f)
        Box(
            Modifier.align(Alignment.CenterStart).padding(start = 8.dp).size(30.dp)
                .graphicsLayer { alpha = p; val k = if (p >= 1f) 1.15f else 0.6f + 0.4f * p; scaleX = k; scaleY = k }
                .clip(CircleShape).background(tones().text.copy(alpha = 0.1f)),
            contentAlignment = Alignment.Center,
        ) { Icon(Glyphs.Reply, contentDescription = null, tint = tones().text, modifier = Modifier.size(16.dp)) }
    }
    Row(
        Modifier
            .fillMaxWidth()
            .graphicsLayer { translationX = swipe.value }
            .then(
                if (onReply == null || message.deleted) Modifier else Modifier.pointerInput(message.id) {
                    var ticked = false
                    detectHorizontalDragGestures(
                        onDragEnd = {
                            if (swipe.value >= replyAt) onReply()
                            ticked = false
                            scope.launch { swipe.animateTo(0f, spring(dampingRatio = 0.5f, stiffness = Spring.StiffnessMediumLow)) }
                        },
                        onDragCancel = { scope.launch { swipe.animateTo(0f) } },
                    ) { change, amount ->
                        if (swipe.value + amount * 0.75f > 0f || swipe.value > 0f) change.consume()
                        val next = (swipe.value + amount * 0.75f).coerceIn(0f, with(density) { 84.dp.toPx() })
                        scope.launch { swipe.snapTo(next) }
                        if (!ticked && next >= replyAt) { ticked = true; haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove) }
                        if (next < replyAt) ticked = false
                    }
                },
            )
            .padding(top = if (run.first) 8.dp else 2.dp),
        horizontalArrangement = if (message.outgoing) Arrangement.End else Arrangement.Start,
        verticalAlignment = Alignment.Bottom,
    ) {
        if (showsSender) {
            // Only the last of a run carries the avatar; the others keep its place.
            if (run.last) Avatar(message.sender, size = 28) else Spacer(Modifier.width(28.dp))
            Spacer(Modifier.width(6.dp))
        }
        Column(horizontalAlignment = if (message.outgoing) Alignment.End else Alignment.Start) {
            if (showsSender && run.first) {
                // Over the words. Their picture is beside the last of the run.
                Text(
                    profiles.nameOf(message.sender), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold,
                    color = inkFor(message.sender, profiles).color(dark), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 4.dp),
                )
            }
            val visual = if (message.deleted) emptyList() else message.attachments.filter { it.isVisual }
            val others = if (message.deleted) emptyList() else message.attachments.filter { !it.isVisual }
            val onlyPictures = visual.isNotEmpty() && others.isEmpty() && message.text.isEmpty()
            // Pictures alone (not forwarded, not a reply): shown without a bubble.
            val bare = onlyPictures && !message.forwarded && message.replyTo == null
            // Two or more: cards that never have a bubble behind them. What came
            // with them has its own, and an arrow goes from it to the cards.
            val isAlbum = visual.size > 1
            // Pictures with nothing else: the time goes on them.
            val timeOnPictures = onlyPictures && (bare || !isAlbum)
            val openMenu: () -> Unit = { if (!message.deleted) menuOpen = true }
            val pictures: @Composable () -> Unit = {
                Box {
                    MediaGrid(
                        items = visual,
                        conversationId = conversationId,
                        messageId = message.id,
                        fetching = fetching,
                        onOpen = onOpenAttachment,
                        onDownload = onDownload,
                        onLongPress = openMenu,
                    )
                    if (timeOnPictures) {
                        MessageFooter(
                            message,
                            Color.White,
                            Modifier
                                .align(Alignment.BottomEnd)
                                .padding(6.dp)
                                .background(Color.Black.copy(alpha = 0.4f), CircleShape)
                                .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
            }
            var bubbleSize by remember { mutableStateOf(IntSize.Zero) }
            val arrowColor = when {
                !message.outgoing -> tones().arrow
                ink == Ink.Marigold -> tones().arrived
                else -> ink.color(dark)
            }
            val outlines: () -> List<MessageOutline> = {
                listOfNotNull(
                    if (isAlbum) albumOutline(visual.size, message.outgoing) else null,
                    when {
                        isAlbum && bare -> null
                        isAlbum -> albumWordsOutline(shape, { bubbleSize }, message.outgoing)
                        // Cut by its own corners and by the bubble's.
                        bare -> MessageOutline(corners(PictureCorner))
                        else -> MessageOutline(shape)
                    },
                )
            }
            Box(Modifier.litUp(lit, outlines, onLitOut)) {
                Column(
                    horizontalAlignment = if (message.outgoing) Alignment.End else Alignment.Start,
                    verticalArrangement = Arrangement.spacedBy(AlbumGap),
                ) {
                    if (isAlbum) pictures()
                    if (!isAlbum || !bare) Surface(
                        color = if (bare) Color.Transparent else bubbleColor,
                        shape = shape,
                        border = if (message.deleted) androidx.compose.foundation.BorderStroke(1.dp, tones().secondary.copy(alpha = 0.6f)) else null,
                        modifier = Modifier
                            .then(if (poll == null) Modifier.widthIn(max = 300.dp) else Modifier.widthIn(max = PollWidth).fillMaxWidth())
                            .then(if (isAlbum) Modifier.onSizeChanged { bubbleSize = it }.albumArrow(message.outgoing, arrowColor) else Modifier)
                            .linkActions(message, openLink)
                            .then(with(pressed) { Modifier.forgetsLink() })
                            .combinedClickable(
                                onClick = {
                                    val link = pressed.link
                                    if (link != null) {
                                        openLink(link)
                                    } else if (message.outgoing && message.status == MessageStatus.FAILED) {
                                        retrying = true
                                    } else if (paid != null) {
                                        money?.open?.invoke(paid)
                                    }
                                },
                                onLongClick = {
                                    val link = pressed.link
                                    if (link != null) holdLink(link) else if (!message.deleted) menuOpen = true
                                },
                                // Double-tap: a heart, with a little burst of them.
                                // On a poll, it's someone choosing two answers.
                                onDoubleClick = {
                                    if (!message.deleted && poll == null && paid == null) {
                                        if (mine != "❤️") onReact("❤️")
                                        hearts++
                                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                    }
                                },
                            ),
                    ) {
                        val preview = message.preview?.takeUnless { message.deleted }
                        val hasPicture = visual.isNotEmpty() && !isAlbum
                        Column(
                            if (bare) Modifier.width(MediaWidth)
                            // A link's card is as wide as a picture; the words keep to it.
                            else (if (hasPicture || preview?.fromPage == true) Modifier.width(MediaWidth + 6.dp) else Modifier)
                                .padding(
                                    top = if (message.replyTo == null && (hasPicture || (preview != null && !message.forwarded))) 3.dp else 8.dp,
                                    bottom = if (timeOnPictures) 3.dp else 8.dp,
                                ),
                        ) {
                            if (message.forwarded && !message.deleted) {
                                Row(
                                    Modifier.padding(start = 12.dp, end = 12.dp, bottom = 4.dp).graphicsLayer { alpha = 0.7f },
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    Icon(Glyphs.Share, contentDescription = null, modifier = Modifier.size(12.dp), tint = LocalContentColor.current)
                                    Text("Forwarded", fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                                }
                            }
                            if (message.replyTo != null || (message.alsoInChat && onOpenThread != null)) {
                                Quote(message, textColor, onOpenThread, onLongPress = openMenu, Modifier.padding(horizontal = 12.dp))
                                Spacer(Modifier.size(4.dp))
                            }
                            if (hasPicture) {
                                // Nearly to the bubble's edge.
                                Box(Modifier.padding(horizontal = if (bare) 0.dp else 3.dp)) { pictures() }
                                if (!timeOnPictures) Spacer(Modifier.size(4.dp))
                            }
                            others.forEach { attachment ->
                                val ref = AttachmentRef(conversationId, message.id, attachment.position)
                                Box(Modifier.padding(horizontal = 12.dp)) {
                                    if (attachment.kind == AttachmentKind.VOICE) {
                                        VoiceNoteRow(attachment, fetching = ref in fetching, color = textColor, onDownload = { onDownload(ref) })
                                    } else {
                                        FileRow(
                                            attachment,
                                            fetching = ref in fetching,
                                            outgoing = message.outgoing,
                                            color = textColor,
                                            onOpen = { onOpenAttachment(attachment) },
                                            onDownload = { onDownload(ref) },
                                            onLongPress = openMenu,
                                        )
                                    }
                                }
                                Spacer(Modifier.size(4.dp))
                            }
                            if (preview != null) {
                                val fill = LocalFillPreview.current
                                LaunchedEffect(message.id) { fill(conversationId, message) }
                                // Nearly to the bubble's edge, like a picture.
                                LinkPreviewView(
                                    preview,
                                    message.id,
                                    conversationId,
                                    textColor,
                                    Modifier.padding(horizontal = 3.dp).then(with(pressed) { Modifier.isLink(preview.url) }),
                                )
                                Spacer(Modifier.size(6.dp))
                            }
                            val inBubble = Modifier.padding(start = 14.dp, end = 12.dp)
                            // In its thread: whether it's in the chat as well.
                            val inThread = onOpenThread == null
                            if (message.deleted) {
                                Text("Message deleted", color = textColor, fontStyle = FontStyle.Italic, modifier = inBubble)
                            } else if (poll != null) {
                                PollCard(
                                    poll,
                                    message,
                                    PollColors(bubbleColor, textColor, message.outgoing),
                                    pressed,
                                    polls,
                                    onLongPress = openMenu,
                                    modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 1.dp),
                                ) { MessageFooter(message, textColor, inThread = inThread) }
                            } else if (paid != null) {
                                MoneyCard(
                                    paid,
                                    PollColors(bubbleColor, textColor, message.outgoing),
                                    money,
                                    money?.me ?: polls?.me.orEmpty(),
                                    modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 1.dp),
                                ) { MessageFooter(message, textColor, inThread = inThread) }
                            } else if (message.text.isNotEmpty()) {
                                MessageParts(message.text, message.blocks, textColor, pressed, inBubble)
                            }
                            if (!timeOnPictures && poll == null && paid == null) MessageFooter(message, textColor, Modifier.padding(horizontal = 12.dp), inThread)
                        }
                    }
                }
                HeartBurst(hearts, Modifier.align(Alignment.Center))
                if (menuOpen) {
                    var selecting by remember { mutableStateOf(false) }
                    MessageMenu(
                        message = message,
                        polls = polls,
                        bubbleColor = bubbleColor,
                        textColor = textColor,
                        shape = shape,
                        mine = mine,
                        selecting = selecting,
                        onDismiss = { menuOpen = false },
                        onReact = { emoji -> menuOpen = false; onReact(if (mine == emoji) null else emoji) },
                        onMore = { menuOpen = false; onMoreReactions() },
                    ) {
                        onReply?.let { reply -> MenuAction("Reply", Glyphs.Reply) { menuOpen = false; reply() } }
                        if (isGroup) onReplyInThread?.let { replyInThread -> MenuAction("Reply in thread", Glyphs.Thread) { menuOpen = false; replyInThread() } }
                        if (message.text.isNotEmpty()) {
                            MenuAction("Copy", Glyphs.Copy) { menuOpen = false; clipboard.setText(AnnotatedString(message.text)); showToast("Copied") }
                            MenuAction("Select text", Glyphs.SelectText) { selecting = true }
                        }
                        if (!message.vanish) onForward?.let { forward -> MenuAction("Forward", Glyphs.Share) { menuOpen = false; forward() } }
                        if (saving != null && message.canBeSaved) {
                            if (message.saved) MenuAction("Remove from saved", Glyphs.BookmarkFilled) { menuOpen = false; saving.unsave(message) }
                            else MenuAction("Save", Glyphs.Bookmark) { menuOpen = false; saving.save(message) }
                            MenuAction(if (message.remindAtMs == null) "Remind me" else "Change reminder", Glyphs.Bell) { menuOpen = false; saving.remind(message) }
                        }
                        if (info != null) MenuAction("Info", Glyphs.Info) { menuOpen = false; info.message(message) }
                        if (polls != null && message.canClosePoll) {
                            MenuAction("Close poll", Glyphs.Lock) { menuOpen = false; closingPoll = true }
                        }
                        // Not a poll: people voted on what it says.
                        if (message.outgoing && message.text.isNotEmpty() && poll == null && paid == null) {
                            MenuAction("Edit", Glyphs.Pencil) { menuOpen = false; onEdit() }
                        }
                        // An expense is deleted from its own page: the card alone changes no balance.
                        if (message.outgoing && paid == null) {
                            MenuAction("Delete for everyone", Glyphs.Trash, danger = true, last = true) { menuOpen = false; onDelete() }
                        } else if (report != null && !message.system && !message.outgoing) {
                            MenuAction("Report", Glyphs.Warning, danger = true, last = true) { menuOpen = false; report(ReportTarget(message.sender, conversationId, message)) }
                        }
                    }
                }
            }
            if (message.reactions.isNotEmpty()) {
                ReactionPills(
                    message.reactions,
                    onToggle = { emoji, isMine -> onReact(if (isMine) null else emoji) },
                    // Up over the bubble's edge, with no more room under them for it.
                    modifier = Modifier.layout { pills, limits ->
                        val up = 9.dp.roundToPx()
                        val placed = pills.measure(limits)
                        layout(placed.width, placed.height - up) { placed.place(0, -up) }
                    }.padding(horizontal = 10.dp),
                    atEnd = message.outgoing,
                )
            }
            val thread = message.thread
            if (thread != null && onOpenThread != null) {
                ThreadSummaryChip(thread, onOpenThread, Modifier.padding(top = 4.dp))
            }
        }
    }
    }
}

/** Five hearts that float up and out from the middle of a bubble, then go. */
@Composable
private fun HeartBurst(trigger: Int, modifier: Modifier = Modifier) {
    if (trigger == 0 || reduceMotion()) return
    val progress = remember(trigger) { Animatable(0f) }
    LaunchedEffect(trigger) { progress.animateTo(1f, tween(900, easing = CubicBezierEasing(0.2f, 0.8f, 0.3f, 1f))) }
    if (progress.value >= 1f) return
    val flights = listOf(Triple(-34f, -46f, -18f), Triple(-10f, -60f, 8f), Triple(14f, -54f, 20f), Triple(34f, -40f, 30f), Triple(0f, -30f, -6f))
    Box(modifier.clearAndSetSemantics {}) {
        flights.forEachIndexed { i, (x, y, r) ->
            val p = (progress.value - i * 0.04f).coerceIn(0f, 1f)
            Text(
                "❤️",
                fontSize = 22.sp,
                modifier = Modifier.graphicsLayer {
                    translationX = x.dp.toPx() * p; translationY = y.dp.toPx() * p
                    val k = 0.3f + 0.8f * p; scaleX = k; scaleY = k
                    rotationZ = r * p
                    alpha = if (p < 0.25f) p / 0.25f else 1 - (p - 0.25f) / 0.75f
                },
            )
        }
    }
}

/** Whether we're connected, for "Waiting to send". */
val LocalOnline = androidx.compose.runtime.compositionLocalOf { true }

/** "Couldn't send": it stayed on this phone; try again, or delete it. */
@Composable
private fun RetrySheet(onRetry: () -> Unit, onDelete: () -> Unit, onDismiss: () -> Unit) {
    val t = tones()
    ScreenDialog(onDismiss) {
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f))
                .clickable(indication = null, interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }, onClick = onDismiss),
        ) {
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth().clip(RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)).background(t.home)
                    .clickable(indication = null, interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }) {}
                    .navigationBarsPadding().padding(top = 10.dp, bottom = 30.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(Modifier.align(Alignment.CenterHorizontally).size(40.dp, 5.dp).clip(CircleShape).background(t.line))
                Column(Modifier.padding(horizontal = 22.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("Couldn't send", style = displayStyle(21.sp), color = t.text)
                    Text("It stayed on this phone. Try again, or delete it.", fontSize = 14.sp, color = t.secondary)
                }
                Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    BigButton("Try again", enabled = true, onClick = onRetry)
                    Box(
                        Modifier.fillMaxWidth().height(50.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onDelete),
                        contentAlignment = Alignment.Center,
                    ) { Text("Delete", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.danger) }
                }
            }
        }
    }
}

/** When it was sent, whether it was edited, and how far it got. */
@Composable
private fun MessageFooter(message: MessageView, color: Color, modifier: Modifier = Modifier, inThread: Boolean = false) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        if (message.edited && !message.deleted) Text("edited", style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
        // Written by Claude for its sender (docs/TEAMS.md).
        val via = message.via
        if (via != null && !message.deleted) Text("with $via", style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
        if (message.silent && message.outgoing && !message.deleted) {
            Icon(Glyphs.BellSlash, contentDescription = "Sent without a sound", tint = color.copy(alpha = 0.7f), modifier = Modifier.size(12.dp).align(Alignment.CenterVertically))
        }
        if (message.saved && !message.deleted) {
            Icon(Glyphs.BookmarkFilled, contentDescription = "Saved", tint = color.copy(alpha = 0.7f), modifier = Modifier.size(11.dp).align(Alignment.CenterVertically))
        }
        if (message.alsoInChat && inThread) Text("also in the chat", style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
        when {
            message.outgoing && message.status == MessageStatus.FAILED ->
                Text("Couldn't send. Tap to retry", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold, color = Color(0xFFFF8A7A))
            message.outgoing && message.status == MessageStatus.SENDING && !LocalOnline.current ->
                Text("Waiting to send", style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
            else -> Text(shortTime(message.sentAtMs, LocalToday.current), style = MaterialTheme.typography.labelSmall, color = color.copy(alpha = 0.7f))
        }
        val status = when (message.status) {
            MessageStatus.SENDING -> "sending"
            MessageStatus.FAILED -> "failed"
            MessageStatus.SENT -> "✓"
            MessageStatus.READ -> "✓✓"
            MessageStatus.RECEIVED -> ""
        }
        if (status.isNotEmpty()) {
            Text(
                status,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = if (message.status == MessageStatus.READ) FontWeight.Bold else null,
                color = color.copy(alpha = if (message.status == MessageStatus.READ) 1f else 0.7f),
                modifier = Modifier.semantics {
                    contentDescription = when (message.status) {
                        MessageStatus.READ -> "Read"
                        MessageStatus.SENT -> "Sent"
                        else -> status
                    }
                },
            )
        }
    }
}

@Composable
private fun InfoDialog(conversationId: String, state: UiState, model: AppViewModel, onDismiss: () -> Unit) {
    val conversation = state.openConversation
    val name = conversation?.let { state.profiles.nameOf(it) }
    val isGroup = conversation?.kind == ConversationKind.GROUP
    val activeGroup = isGroup && conversation?.active == true && !conversation.leaving
    val canLeave = conversation?.active == true && !conversation.leaving
    var members by remember { mutableStateOf<List<MemberView>>(emptyList()) }
    var safety by remember { mutableStateOf<SafetyNumber?>(null) }
    var check by remember { mutableStateOf<com.qwantarc.messenger.core.ChatCheck?>(null) }
    var newMembers by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmLeave by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf<ChatConfirm?>(null) }
    var muteMenu by remember { mutableStateOf(false) }
    var addingPeople by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<MemberView?>(null) }
    var showsSaved by remember { mutableStateOf(false) }
    var showsExpenses by remember { mutableStateOf(false) }
    var searches by remember { mutableStateOf(false) }
    var showsShared by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    suspend fun reload() {
        try {
            members = model.members(conversationId)
            if (conversation?.kind == ConversationKind.DIRECT && conversation.active) {
                safety = runCatching { model.safetyNumber(conversationId) }.getOrNull()
            }
            if (conversation?.active == true && !conversation.fellBehind) {
                check = runCatching { model.chatCheck(conversationId) }.getOrNull()
            }
        } catch (e: Exception) {
            error = e.userMessage
        }
    }
    LaunchedEffect(conversationId) { reload() }

    // One page, as in the design: who it is, three big actions, then cards.
    ScreenDialog(onDismiss, lightTop = !isDark()) {
        val t = tones()
        HeaderPage(
            header = {
                Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 16.dp, end = 16.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier.size(40.dp).clip(CircleShape).background(t.text).clickable(onClick = onDismiss)
                            .semantics { contentDescription = "Back to chat"; role = Role.Button },
                        contentAlignment = Alignment.Center,
                    ) { Icon(Glyphs.Back, contentDescription = null, tint = t.home, modifier = Modifier.size(18.dp)) }
                    Text(
                        if (isGroup) "Group" else "Contact", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = t.text,
                        textAlign = TextAlign.Center, modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.size(40.dp))
                }
            },
        ) { top ->
            HomeGround(Modifier.matchParentSize())
            Column(Modifier.fillMaxSize().navigationBarsPadding().imePadding()) {
                Column(
                    Modifier.fillMaxSize().verticalScroll(top.scroll).padding(top).padding(start = 16.dp, end = 16.dp, bottom = 44.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    conversation?.let { c ->
                        if (isGroup) {
                            GroupHeroCard(c, members, model)
                            GroupMembersCard(members, activeGroup, onAdd = { addingPeople = true }, onRemove = { removing = it })
                        } else Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            // Tap the picture (photo, sticker or initials) to see it full size.
                            val photo = LocalProfilePhotos.current[c.title]
                            var viewing by remember { mutableStateOf(false) }
                            Box(Modifier.clip(RoundedCornerShape(36.dp)).clickable(onClickLabel = "Show picture") { viewing = true }) {
                                Avatar(c.title, size = 108, stamp = true)
                            }
                            if (viewing) AvatarViewer(name ?: c.title, photo, onDismiss = { viewing = false }) { side ->
                                Avatar(c.title, size = side.value.toInt(), stamp = true)
                            }
                            Text(state.profiles.bareNameOf(c.title), style = displayStyle(28.sp), color = t.text, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 8.dp))
                            Text("@${c.title}", fontSize = 14.5.sp, color = t.secondary)
                            PersonDetails(c.title)
                            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 4.dp, bottom = 14.dp)) {
                                Icon(Glyphs.Lock, contentDescription = null, tint = t.secondary, modifier = Modifier.size(12.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("Sealed end to end", fontSize = 13.sp, fontWeight = FontWeight.Medium, color = t.secondary)
                            }
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            InfoAction("Message", Glyphs.Chats, filled = true, modifier = Modifier.weight(1f), onClick = onDismiss)
                            InfoAction("Map", Glyphs.Map, modifier = Modifier.weight(1f)) { onDismiss(); model.openMap() }
                            InfoAction(if (c.archived) "Unarchive" else "Archive", Glyphs.Archive, modifier = Modifier.weight(1f)) { model.setArchived(c.id, !c.archived) }
                        }
                        KitCard(radius = 24.dp) {
                            KitRow("Expenses", modifier = Modifier.clickable(role = Role.Button) { showsExpenses = true }) { KitChevron() }
                            KitRow("Search this chat", modifier = Modifier.clickable(role = Role.Button) { searches = true }) { KitChevron() }
                            KitRow("Photos, files and links", modifier = Modifier.clickable(role = Role.Button) { showsShared = true }) { KitChevron() }
                            KitRow("Saved messages", modifier = Modifier.clickable(role = Role.Button) { showsSaved = true }) { KitChevron() }
                        }
                        InfoCard {
                            Column(Modifier.padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                Row(verticalAlignment = Alignment.Bottom) {
                                    Text("Mute", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text, modifier = Modifier.weight(1f))
                                    Text(
                                        when (val until = c.mutedUntilMs) {
                                            null -> "Off"
                                            mutedForever() -> "Always"
                                            else -> "Until " + java.text.DateFormat.getDateTimeInstance(java.text.DateFormat.MEDIUM, java.text.DateFormat.SHORT).format(java.util.Date(until))
                                        },
                                        fontSize = 13.5.sp, color = t.secondary,
                                    )
                                }
                                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                    FilterChip("Off", selected = c.mutedUntilMs == null) { model.unmute(c.id) }
                                    FilterChip("8 hours", selected = false) { model.mute(c.id, 8 * HOUR) }
                                    FilterChip("1 week", selected = false) { model.mute(c.id, 7 * 24 * HOUR) }
                                    FilterChip("Always", selected = c.mutedUntilMs == mutedForever()) { model.mute(c.id, null) }
                                }
                            }
                            if (isGroup) {
                                InfoDivider()
                                Column(Modifier.padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                    Text("Notify me about", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text)
                                    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        com.qwantarc.messenger.core.NotificationLevel.entries.forEach { level ->
                                            FilterChip(level.title, selected = c.level == level) { model.setLevel(c.id, level) }
                                        }
                                    }
                                }
                            }
                            InfoDivider()
                            InfoToggle("Lock chat", "Only your fingerprint, face or screen lock opens it. Your list shows “Locked chat”, and notifications just say “New message”.", c.locked) { model.setLocked(c.id, it) }
                            if (c.kind == ConversationKind.DIRECT && c.active && !c.blocked) {
                                InfoDivider()
                                InfoToggle("Vanish mode", "For both of you: messages disappear once they’re seen and the chat is closed, and the other person is told about screenshots. Or swipe up at the end of the chat.", c.vanishMode) { model.setVanishMode(c.id, it) }
                            }
                            if (!c.archived) {
                                InfoDivider()
                                InfoToggle("Pin to top", "A big card at the top of your chats.", c.pinned) { model.setPinned(c.id, it) }
                            }
                        }
                    }
                    if (canLeave) {
                        InfoCard(
                            title = "Location",
                            foot = "Your location is end-to-end encrypted. Only the people in this chat see it, only while you share, and you can stop at any time.",
                        ) {
                            LocationControls(conversationId, state, model) {
                                onDismiss()
                                model.openMap()
                            }
                        }
                    }
                    if (false) {
                        InfoCard(title = "Members", detail = "${members.size}") {
                            members.forEach { member ->
                                InfoDivider()
                                Row(Modifier.padding(vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Avatar(member.username, size = 38, stamp = true)
                                    Spacer(Modifier.width(12.dp))
                                    Text(member.username, fontSize = 15.5.sp, fontWeight = FontWeight.Medium, color = t.text, modifier = Modifier.weight(1f))
                                    if (member.isMe) Text("You", fontSize = 13.sp, color = t.secondary)
                                    if (activeGroup && !member.isMe) {
                                        Text(
                                            "Remove", fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, color = t.danger,
                                            modifier = Modifier.clickable {
                                                scope.launch {
                                                    try { model.removeMember(conversationId, member.username); reload() } catch (e: Exception) { error = e.userMessage }
                                                }
                                            }.padding(6.dp),
                                        )
                                    }
                                }
                            }
                            if (activeGroup) {
                                InfoDivider()
                                Row(Modifier.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Box(Modifier.size(38.dp).clip(RoundedCornerShape(13.dp)).background(Palette.Marigold), contentAlignment = Alignment.Center) {
                                        Icon(Glyphs.Plus, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(18.dp))
                                    }
                                    Spacer(Modifier.width(12.dp))
                                    Box(Modifier.weight(1f)) {
                                        if (newMembers.isEmpty()) Text("Add someone: alice, bob", fontSize = 15.5.sp, color = t.secondary)
                                        androidx.compose.foundation.text.BasicTextField(
                                            value = newMembers, onValueChange = { newMembers = it }, singleLine = true,
                                            textStyle = androidx.compose.ui.text.TextStyle(fontSize = 15.5.sp, color = t.text),
                                            cursorBrush = androidx.compose.ui.graphics.SolidColor(t.text),
                                            modifier = Modifier.fillMaxWidth().semantics { contentDescription = "Add someone" },
                                        )
                                    }
                                    if (parseUsernames(newMembers).isNotEmpty()) {
                                        Text(
                                            "Add", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = t.text,
                                            modifier = Modifier.clickable {
                                                scope.launch {
                                                    try {
                                                        model.addMembers(conversationId, parseUsernames(newMembers))
                                                        newMembers = ""; error = null; reload()
                                                    } catch (e: Exception) { error = e.userMessage }
                                                }
                                            }.padding(6.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                    safety?.let { number ->
                        InfoCard(
                            title = "Safety number", detail = "60 digits",
                            foot = "Compare these digits with ${name ?: "them"} in person, or scan each other's code. If they match, nobody is listening in the middle.",
                        ) { SafetyNumberCard(number) }
                    }
                    check?.let { now ->
                        InfoCard(
                            title = "This chat right now", detail = "version ${now.epoch}",
                            foot = "Compare this with everyone in the chat, at the same version. The same code means the server has shown you all the same chat; a different one means it hasn't, so tell the others before you share anything sensitive.",
                        ) {
                            Text(
                                now.code, fontFamily = FontFamily.Monospace, fontSize = 20.sp, fontWeight = FontWeight.SemiBold,
                                color = t.text, modifier = Modifier.padding(vertical = 10.dp),
                            )
                        }
                    }
                    InfoCard(title = "Paper for this chat", detail = shownPaper(conversationId).label, foot = "Only on this device.") {
                        ChatPaperChooser(conversationId)
                    }
                    conversation?.let { c ->
                        InfoCard {
                            if (canLeave) {
                                InfoDanger(if (isGroup) "Leave group" else "End chat", enabled = !leaving) { confirmLeave = true }
                            } else if (c.leaving) {
                                Text("Leaving. The others see it once one of them is online.", fontSize = 13.5.sp, color = t.secondary, modifier = Modifier.padding(vertical = 14.dp))
                            }
                            if (c.kind == ConversationKind.DIRECT) {
                                InfoDivider()
                                if (c.blocked) {
                                    InfoDanger("Unblock ${name ?: c.title}", color = t.text) { model.setBlocked(c.title, false) }
                                } else {
                                    InfoDanger("Block ${name ?: c.title}") { confirm = ChatConfirm.Block(c) }
                                }
                                LocalReport.current?.let { report ->
                                    InfoDivider()
                                    InfoDanger("Report ${name ?: c.title}") { report(ReportTarget(c.title)) }
                                }
                            }
                            InfoDivider()
                            InfoDanger("Clear chat") { confirm = ChatConfirm.Clear(c) }
                            InfoDivider()
                            InfoDanger("Delete chat") { confirm = ChatConfirm.Delete(c) }
                        }
                        Text(
                            if (isGroup) "You stop getting this group’s messages, and the others see that you left." else "Ends the chat for both of you. You can start a new one any time.",
                            fontSize = 12.5.sp, color = t.secondary, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                        )
                    }
                    error?.let { Text(it, color = t.danger, fontSize = 13.sp) }
                }
            }
        }
    }

    confirm?.let { c ->
        ChatConfirmDialog(c, model) {
            confirm = null
            if (c is ChatConfirm.Delete) onDismiss()
        }
    }

    fun open(to: com.qwantarc.messenger.Destination) {
        onDismiss()
        model.go(to)
    }
    if (showsExpenses) {
        ScreenDialog({ showsExpenses = false }, lightTop = !isDark()) {
            androidx.activity.compose.BackHandler { showsExpenses = false }
            KitPage("Expenses", onBack = { showsExpenses = false }, back = if (isGroup) "Group" else "Contact") { ChatExpenses(conversationId, state, model) }
        }
    }
    if (searches) {
        ScreenDialog({ searches = false }, lightTop = !isDark()) {
            ChatSearchPage(state, model, conversationId, onBack = { searches = false }, onOpen = ::open)
        }
    }
    if (showsShared) {
        // White icons over pictures.
        var pictures by remember { mutableStateOf(false) }
        ScreenDialog({ showsShared = false }, lightTop = !pictures && !isDark()) {
            SharedPage(model, conversationId, back = "info", onBack = { showsShared = false }, onPictures = { pictures = it }, onOpen = ::open)
        }
    }
    if (showsSaved) {
        ScreenDialog({ showsSaved = false }, lightTop = !isDark()) {
            SavedPage(state, model, conversationId, back = "Info", onBack = { showsSaved = false }, onOpen = ::open)
        }
    }

    if (addingPeople) {
        AddPeopleScreen(conversationId, members.filter { !it.otherKeys }.map { it.username }, state, model, onDone = {
            addingPeople = false
            scope.launch { kotlinx.coroutines.delay(500); reload() }
        }) { addingPeople = false }
    }

    removing?.let { member ->
        ConfirmSheet(
            "Remove ${state.profiles.nameOf(member.username)}?",
            "${state.profiles.nameOf(member.username)} stops getting new messages from ${name ?: "the group"}. Everyone sees that you removed them.",
            "Remove",
            onConfirm = {
                removing = null
                scope.launch {
                    try { model.removeMember(conversationId, member.username); reload() } catch (e: Exception) { error = e.userMessage }
                }
            },
        ) { removing = null }
    }

    if (confirmLeave) {
        ConfirmSheet(
            if (isGroup) "Leave ${conversation?.title ?: "this group"}?" else "End this chat?",
            if (isGroup) "You stop getting its messages, and the others see that you left. Someone in it can add you back."
            else "${name ?: "They"} will see that you left. You can start a new chat later.",
            if (isGroup) "Leave group" else "End chat",
            onConfirm = {
                confirmLeave = false
                leaving = true
                scope.launch {
                    try {
                        model.leave(conversationId)
                        onDismiss()
                    } catch (e: Exception) {
                        error = e.userMessage
                    } finally {
                        leaving = false
                    }
                }
            },
        ) { confirmLeave = false }
    }
}

private enum class SharingChoice(val label: String) {
    HOUR("For 1 hour"),
    END_OF_DAY("Until end of day"),
    UNTIL_STOPPED("Until I stop");

    fun untilMs(): Long? = when (this) {
        HOUR -> System.currentTimeMillis() + 3_600_000L
        END_OF_DAY -> Calendar.getInstance().apply {
            set(Calendar.HOUR_OF_DAY, 23)
            set(Calendar.MINUTE, 59)
            set(Calendar.SECOND, 0)
        }.timeInMillis
        UNTIL_STOPPED -> null
    }
}

/** Location permissions still missing; notifications too (the sharing notice). */
internal fun missingPermissions(context: Context): Array<String> = buildList {
    if (!LocationSharingService.hasLocationPermission(context)) {
        add(Manifest.permission.ACCESS_FINE_LOCATION)
        add(Manifest.permission.ACCESS_COARSE_LOCATION)
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
    ) {
        add(Manifest.permission.POST_NOTIFICATIONS)
    }
}.toTypedArray()

/** Share my location (and see who shares theirs) in a chat's info. */
@Composable
private fun LocationControls(conversationId: String, state: UiState, model: AppViewModel, onShowMap: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val share = state.locationShare(conversationId)
    val theirs = state.sharedLocations.filter { it.conversationId == conversationId }
    var choosing by remember { mutableStateOf(false) }
    var pending by remember { mutableStateOf<SharingChoice?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    fun start(choice: SharingChoice) {
        scope.launch {
            try {
                model.startSharingLocation(conversationId, choice.untilMs())
                error = null
            } catch (e: Exception) {
                error = e.userMessage
            }
        }
    }
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        val choice = pending ?: return@rememberLauncherForActivityResult
        pending = null
        if (LocationSharingService.hasLocationPermission(context)) {
            start(choice)
        } else {
            error = "Allow location access to share your location."
        }
    }

    val t = tones()
    if (share != null) {
        InfoRow("Sharing your location", Glyphs.Location, hint = sharingUntilText(share.untilMs))
        InfoDivider()
        InfoRow("Stop sharing my location", color = t.danger) {
            scope.launch {
                try {
                    model.stopSharingLocation(conversationId)
                } catch (e: Exception) {
                    error = e.userMessage
                }
            }
        }
    } else {
        InfoRow("Share my location", Glyphs.Location, color = MaterialTheme.colorScheme.primary) { choosing = true }
    }
    if (theirs.isNotEmpty()) {
        val who = theirs.singleOrNull()?.let { "${state.profiles.nameOf(it.username)} is" } ?: "${theirs.size} people are"
        InfoDivider()
        InfoRow("$who sharing their location", Glyphs.Map, color = MaterialTheme.colorScheme.primary, onClick = onShowMap)
    }
    error?.let { Text(it, fontSize = 13.sp, color = t.danger, modifier = Modifier.padding(bottom = 10.dp)) }

    if (choosing) LiveLocationSheet(conversationId, state, model) { choosing = false }
}

/** The QR code and the 60 digits to compare with the other person. */
@Composable
private fun SafetyNumberCard(number: SafetyNumber) {
    Column(Modifier.fillMaxWidth().padding(vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        remember(number.qrPayload) { qrCode(number.qrPayload) }?.let { image ->
            Image(
                bitmap = image,
                contentDescription = "Safety number QR code",
                filterQuality = FilterQuality.None,
                modifier = Modifier.size(180.dp).align(Alignment.CenterHorizontally),
            )
        }
        Text(
            number.digits.split(" ").chunked(4).joinToString("\n") { it.joinToString("  ") },
            fontFamily = FontFamily.Monospace, fontSize = 16.5.sp, lineHeight = 23.sp, letterSpacing = 0.sp,
            color = tones().text, textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

/** "alice is typing" with three dots that pulse in turn. */
@Composable
private fun TypingIndicator(names: List<String>, isGroup: Boolean, modifier: Modifier = Modifier) {
    val text = when (names.size) {
        0 -> ""
        1 -> if (isGroup) "${names[0]} is typing" else "typing"
        2 -> "${names[0]} and ${names[1]} are typing"
        else -> "${names.size} people are typing"
    }
    val description = if (names.size == 1) "${names[0]} is typing" else "${names.joinToString(", ")} are typing"
    val transition = rememberInfiniteTransition(label = "typing")
    val phase by transition.animateFloat(
        initialValue = 0f,
        targetValue = 3f,
        animationSpec = infiniteRepeatable(tween(durationMillis = 900, easing = LinearEasing)),
        label = "dots",
    )
    Row(
        modifier.clearAndSetSemantics { contentDescription = description },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            repeat(3) { index ->
                Box(
                    Modifier
                        .size(6.dp)
                        .alpha(if (phase.toInt() % 3 == index) 1f else 0.35f)
                        .background(MaterialTheme.colorScheme.onSurfaceVariant, CircleShape),
                )
            }
        }
        Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private fun qrCode(payload: String, size: Int = 360): ImageBitmap? = runCatching {
    val matrix = QRCodeWriter().encode(payload, BarcodeFormat.QR_CODE, size, size, mapOf(EncodeHintType.MARGIN to 1))
    val pixels = IntArray(size * size) { i -> if (matrix[i % size, i / size]) android.graphics.Color.BLACK else android.graphics.Color.WHITE }
    Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888).asImageBitmap()
}.getOrNull()

/** Over a chat in vanish mode: what it means, and a way out. */
@Composable
private fun VanishBanner(turnOff: () -> Unit) {
    Row(
        Modifier
            .padding(start = 12.dp, end = 12.dp, top = 10.dp)
            .fillMaxWidth()
            .background(Palette.VanishAccent.copy(alpha = 0.14f), RoundedCornerShape(18.dp))
            .border(1.dp, Palette.VanishAccent.copy(alpha = 0.3f), RoundedCornerShape(18.dp))
            .padding(start = 14.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Glyphs.EyeSlash, contentDescription = null, tint = Palette.VanishAccent, modifier = Modifier.size(22.dp))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text("Vanish mode", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(
                "Seen messages disappear when you close the chat.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Box(
            Modifier
                .height(34.dp)
                .clip(CircleShape)
                .background(Palette.VanishAccent)
                .clickable(role = androidx.compose.ui.semantics.Role.Button, onClick = turnOff)
                .padding(horizontal = 13.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text("Turn off", color = Palette.Ink, fontSize = 13.5.sp, fontWeight = FontWeight.Bold)
        }
    }
}

/**
 * A note in the chat ("You turned on vanish mode"): a dashed pill. One with
 * more to say is a card, which a pill's round ends leave no room for. [onClick]
 * opens what a note about a call leads to.
 */
@Composable
private fun NotePill(text: String, onClick: (() -> Unit)? = null) {
    val color = MaterialTheme.colorScheme.onSurfaceVariant
    // More than fits on a line or two.
    val long = text.length > 60
    val radius = if (long) 16.dp else 13.dp
    val shape = RoundedCornerShape(radius)
    Box(Modifier.fillMaxWidth().padding(vertical = 8.dp), contentAlignment = Alignment.Center) {
        Row(
            Modifier
                .widthIn(max = 330.dp)
                .clip(shape)
                .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClickLabel = "Call info", onClick = onClick) else Modifier)
                // Solid, so the chat's paper doesn't show through the words.
                .background(chatSheetColor())
                .drawBehind {
                    val width = 1.dp.toPx()
                    drawRoundRect(
                        color.copy(alpha = if (long) 0.25f else 0.5f),
                        topLeft = androidx.compose.ui.geometry.Offset(width / 2, width / 2),
                        size = androidx.compose.ui.geometry.Size(size.width - width, size.height - width),
                        cornerRadius = androidx.compose.ui.geometry.CornerRadius(radius.toPx()),
                        style = androidx.compose.ui.graphics.drawscope.Stroke(
                            width = width,
                            pathEffect = if (long) null else androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 3.dp.toPx())),
                        ),
                    )
                }
                .padding(horizontal = if (long) 14.dp else 12.dp, vertical = if (long) 11.dp else 5.dp),
            verticalAlignment = if (long) Alignment.Top else Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (long) 9.dp else 5.dp),
        ) {
            if (long) {
                Icon(Glyphs.Info, contentDescription = null, tint = color, modifier = Modifier.padding(top = 1.5.dp).size(16.dp))
                Text(text, fontSize = 13.sp, lineHeight = 19.sp, color = color, modifier = Modifier.weight(1f, fill = false))
            } else {
                Text(text, style = MaterialTheme.typography.labelMedium, color = color, textAlign = TextAlign.Center, modifier = Modifier.weight(1f, fill = false))
                if (onClick != null) Icon(Glyphs.Info, contentDescription = null, tint = color, modifier = Modifier.size(13.dp))
            }
        }
    }
}

/**
 * Where the vanish-mode notes are and how runs of them fold: only the
 * newest of a run shows.
 */
private class VanishFold(messages: List<MessageView>) {
    class Note(val folded: Boolean, val runEnd: String, val hiddenBefore: Int)
    val notes = mutableMapOf<String, Note>()

    init {
        val run = mutableListOf<String>()
        fun close() {
            val end = run.lastOrNull() ?: return
            run.dropLast(1).forEach { notes[it] = Note(true, end, 0) }
            notes[end] = Note(false, end, run.size - 1)
            run.clear()
        }
        for (m in messages) {
            if (m.system && m.text.endsWith("vanish mode") && m.text.contains(" turned ")) run.add(m.id) else close()
        }
        close()
    }
}

/** Shown while swiping up past the last message: a ring that fills, then "Release". */
@Composable
private fun VanishPullHint(progress: Float, turningOn: Boolean, modifier: Modifier = Modifier) {
    val done = progress >= 1f
    val scale by androidx.compose.animation.core.animateFloatAsState(
        if (done) 1.06f else 1f,
        spring(dampingRatio = 0.5f, stiffness = Spring.StiffnessMedium),
        label = "pull",
    )
    Row(
        modifier
            .graphicsLayer { scaleX = scale; scaleY = scale }
            .background(MaterialTheme.colorScheme.surface, CircleShape)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularProgressIndicator(progress = { progress }, modifier = Modifier.size(20.dp), strokeWidth = 3.dp, color = Palette.VanishAccent)
        Spacer(Modifier.width(8.dp))
        val what = if (turningOn) "on" else "off"
        Text(
            if (done) "Release to turn $what vanish mode" else "Swipe up to turn $what vanish mode",
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

/**
 * How the vanish pull feels, the same as on the iPhone, after Instagram's:
 * a long, deliberate pull (the ring fills over 240 dp of finger travel); the
 * hint lifts 1:1 for the first 45 dp, then stiffly, like a rubber band;
 * light ticks every 12 dp as the tension builds; one crisp click when it's
 * armed; and on release past it a latch: a hard hit and a short damped
 * rumble. Letting go before the click does nothing.
 */
private class VanishPullFeel(density: androidx.compose.ui.unit.Density, private val view: android.view.View) {
    private val threshold = with(density) { 240.dp.toPx() }
    private val linear = with(density) { 45.dp.toPx() }
    private val tickEvery = with(density) { 12.dp.toPx() }
    var distance = 0f
        private set
    var armed = false
        private set
    /** How far the hint has lifted, in px, with the resistance applied. */
    var lift = 0f
        private set
    private var lastTick = 0
    private val vibrator: android.os.Vibrator? =
        if (Build.VERSION.SDK_INT >= 31) view.context.getSystemService(android.os.VibratorManager::class.java)?.defaultVibrator
        else @Suppress("DEPRECATION") view.context.getSystemService(android.os.Vibrator::class.java)

    /** Adds `delta` px of finger travel (negative to pull back); returns 0 to 1. */
    fun pull(delta: Float): Float {
        distance = (distance + delta).coerceAtLeast(0f)
        lift = if (distance <= linear) distance
        else linear + kotlin.math.ln(1f + (distance - linear) / view.resources.displayMetrics.density) * (threshold * 0.35f) / 5f
        val p = (distance / threshold).coerceAtMost(1f)
        val tick = (distance / tickEvery).toInt()
        if (tick != lastTick && p < 1f) play(android.os.VibrationEffect.Composition.PRIMITIVE_TICK, 0.3f + 0.25f * p, android.view.HapticFeedbackConstants.CLOCK_TICK)
        if (p >= 1f && !armed) {
            armed = true
            play(android.os.VibrationEffect.Composition.PRIMITIVE_CLICK, 0.8f, android.view.HapticFeedbackConstants.VIRTUAL_KEY)
        } else if (armed && p < 0.92f) {
            armed = false
            play(android.os.VibrationEffect.Composition.PRIMITIVE_TICK, 0.5f, android.view.HapticFeedbackConstants.CLOCK_TICK)
        }
        lastTick = tick
        return p
    }

    /** Released past the click: a hard hit, then 30 ms later a short low rumble. */
    fun latch() {
        val v = vibrator
        val click = android.os.VibrationEffect.Composition.PRIMITIVE_CLICK
        val low = android.os.VibrationEffect.Composition.PRIMITIVE_LOW_TICK
        if (Build.VERSION.SDK_INT >= 31 && v != null && v.areAllPrimitivesSupported(click, low)) {
            v.vibrate(android.os.VibrationEffect.startComposition()
                .addPrimitive(click, 1f)
                .addPrimitive(low, 0.4f, 30)
                .addPrimitive(low, 0.4f, 40)
                .compose())
        } else if (Build.VERSION.SDK_INT >= 30) {
            view.performHapticFeedback(android.view.HapticFeedbackConstants.CONFIRM)
        } else {
            view.performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS)
        }
    }

    fun reset() {
        distance = 0f
        armed = false
        lastTick = 0
        lift = 0f
    }

    private fun play(primitive: Int, strength: Float, fallback: Int) {
        val v = vibrator
        if (Build.VERSION.SDK_INT >= 30 && v != null && v.areAllPrimitivesSupported(primitive)) {
            v.vibrate(android.os.VibrationEffect.startComposition().addPrimitive(primitive, strength.coerceIn(0f, 1f)).compose())
        } else {
            view.performHapticFeedback(fallback)
        }
    }
}

/**
 * The top of a chat, on glass: a round back button, a pill with their picture
 * and name, and one with the call buttons. Under a group's name are its
 * people; under someone's, only what's worth saying: their status, or nothing
 * at all. Tapping the name opens the chat's details. The iPhone app has the
 * same header (ChatHeader).
 */
@Composable
private fun ChatHeader(conversation: ConversationSummary?, people: String?, typing: Boolean, online: Boolean, onBack: () -> Unit, onCall: ((video: Boolean) -> Unit)?, onInfo: () -> Unit) {
    val t = tones()
    val profiles = LocalProfiles.current
    val name = conversation?.let { profiles.nameOf(it) } ?: ""
    val status = when {
        conversation == null -> ""
        !online -> "Waiting for network"
        typing -> "typing…"
        conversation.vanishMode -> "Vanish mode"
        conversation.kind == ConversationKind.GROUP -> people ?: "Group"
        conversation.restored -> "From your backup"
        !conversation.active -> "This chat has ended"
        else -> profiles.statusOf(conversation.title)?.line().orEmpty()
    }
    val dark = isDark()
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
        Box(
            Modifier
                .pressScale(source)
                .size(44.dp)
                .glass(CircleShape, dark)
                .clickable(interactionSource = source, indication = null, role = androidx.compose.ui.semantics.Role.Button, onClick = onBack)
                .semantics { contentDescription = "Back" },
            contentAlignment = Alignment.Center,
        ) {
            Icon(Glyphs.Back, contentDescription = null, tint = t.text, modifier = Modifier.size(21.dp))
        }
        // As wide as the name, up to what the buttons leave.
        Box(Modifier.weight(1f)) {
            Row(
                Modifier
                    .height(44.dp)
                    .glass(CircleShape, dark)
                    .clickable(onClick = onInfo)
                    .semantics(mergeDescendants = true) {
                        contentDescription = listOf(name.ifEmpty { "Chat" }, status).filter { it.isNotEmpty() }.joinToString(", ") + ". Details"
                    }
                    .padding(start = 4.dp, end = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                if (conversation != null) {
                    ChatAvatar(conversation, size = 36)
                }
                Column {
                    Text(name, style = displayStyle(17.sp), color = t.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (status.isNotEmpty()) {
                        Text(status, fontSize = 12.5.sp, lineHeight = 15.sp, color = if (typing) t.typing else t.text.copy(alpha = 0.75f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
        if (onCall != null) {
            if (conversation?.kind == ConversationKind.GROUP) {
                // One button for both: the names of who's in it need the room.
                var choosing by remember { mutableStateOf(false) }
                Row(
                    Modifier.height(44.dp).glass(CircleShape, dark).clickable(role = androidx.compose.ui.semantics.Role.Button) { choosing = true }
                        .semantics { contentDescription = "Call $name" }.padding(start = 14.dp, end = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(3.dp),
                ) {
                    Icon(Glyphs.Video, contentDescription = null, tint = t.text, modifier = Modifier.size(22.dp))
                    Icon(Glyphs.Down, contentDescription = null, tint = t.text, modifier = Modifier.size(14.dp))
                    PopMenu(choosing, onDismissRequest = { choosing = false }, offset = androidx.compose.ui.unit.DpOffset(0.dp, 14.dp)) {
                        PopMenuItem("Video call", Glyphs.Video, first = true) { choosing = false; onCall(true) }
                        PopMenuItem("Voice call", Glyphs.Phone) { choosing = false; onCall(false) }
                    }
                }
            } else {
                Row(Modifier.height(44.dp).glass(CircleShape, dark).padding(horizontal = 4.dp)) {
                    HeaderButton(Glyphs.Video, "Video call $name") { onCall(true) }
                    HeaderButton(Glyphs.Phone, "Call $name") { onCall(false) }
                }
            }
        }
    }
}

/** One of the buttons sharing the glass at the end of the header. */
@Composable
private fun HeaderButton(icon: androidx.compose.ui.graphics.vector.ImageVector, label: String, onClick: () -> Unit) {
    val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
    Box(
        Modifier.pressScale(source).size(44.dp)
            .clickable(interactionSource = source, indication = null, role = androidx.compose.ui.semantics.Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = tones().text, modifier = Modifier.size(22.dp)) }
}


/** One of the three big buttons under the name in a chat's info. */
@Composable
private fun InfoAction(title: String, icon: androidx.compose.ui.graphics.vector.ImageVector, modifier: Modifier = Modifier, filled: Boolean = false, onClick: () -> Unit) {
    val t = tones()
    val shape = RoundedCornerShape(20.dp)
    val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
    Column(
        modifier.height(64.dp).pressScale(source).clip(shape)
            .background(if (filled) Palette.Marigold else t.surface)
            .then(if (filled) Modifier else Modifier.border(1.dp, t.line, shape))
            .clickable(interactionSource = source, indication = null, onClick = onClick)
            .semantics { role = Role.Button },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(icon, contentDescription = null, tint = if (filled) Palette.Ink else t.text, modifier = Modifier.size(20.dp))
        Spacer(Modifier.height(5.dp))
        Text(title, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = if (filled) Palette.Ink else t.text)
    }
}

/**
 * A rounded card in a chat's info. As on the iPhone, its title stands over it
 * and what there is to explain under it.
 */
@Composable
private fun InfoCard(title: String? = null, detail: String? = null, foot: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val t = tones()
    val shape = RoundedCornerShape(24.dp)
    Column(Modifier.fillMaxWidth()) {
        if (title != null) {
            Row(Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 9.dp), verticalAlignment = Alignment.Bottom) {
                Text(title, style = displayStyle(18.sp), color = t.text, modifier = Modifier.weight(1f).semantics { heading() })
                if (detail != null) Text(detail, fontSize = 13.sp, color = t.secondary)
            }
        }
        Column(Modifier.fillMaxWidth().clip(shape).background(t.surface).border(1.dp, t.line, shape).padding(horizontal = 16.dp, vertical = 6.dp), content = content)
        if (foot != null) {
            Text(foot, fontSize = 13.sp, lineHeight = 18.sp, color = t.secondary, modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp))
        }
    }
}

/** A line of a card: what it says, or with [onClick] does. */
@Composable
private fun InfoRow(label: String, icon: ImageVector? = null, color: Color = tones().text, hint: String? = null, onClick: (() -> Unit)? = null) {
    Row(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier).heightIn(min = 48.dp).padding(vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(13.dp))
        }
        Column {
            Text(label, fontSize = 16.sp, lineHeight = 21.sp, color = color)
            if (hint != null) Text(hint, fontSize = 13.sp, color = tones().secondary)
        }
    }
}

@Composable
private fun InfoDivider() = Box(Modifier.fillMaxWidth().height(1.dp).background(tones().line))

@Composable
private fun InfoToggle(label: String, hint: String, on: Boolean, onChange: (Boolean) -> Unit) {
    val t = tones()
    Row(Modifier.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(label, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text)
            Text(hint, fontSize = 13.sp, lineHeight = 18.sp, color = t.secondary)
        }
        Spacer(Modifier.width(12.dp))
        IosSwitch(checked = on, onCheckedChange = onChange)
    }
}

@Composable
private fun InfoDanger(label: String, enabled: Boolean = true, color: Color? = null, onClick: () -> Unit) {
    val t = tones()
    Text(
        label, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = (color ?: t.danger).copy(alpha = if (enabled) 1f else 0.5f),
        textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth().clickable(enabled = enabled, onClick = onClick).padding(vertical = 16.dp).semantics { role = Role.Button },
    )
}


/** From the attach sheet: share a live location, for how long. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ShareLocationSheet(conversationId: String, title: String, model: AppViewModel, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val t = tones()
    var pending by remember { mutableStateOf<SharingChoice?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    fun start(choice: SharingChoice) {
        scope.launch {
            try { model.startSharingLocation(conversationId, choice.untilMs()); onDismiss() } catch (e: Exception) { error = e.userMessage }
        }
    }
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        val choice = pending ?: return@rememberLauncherForActivityResult
        pending = null
        if (LocationSharingService.hasLocationPermission(context)) start(choice) else error = "Allow location access to share your location."
    }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = RoundedCornerShape(topStart = 26.dp, topEnd = 26.dp), containerColor = t.surface,
    ) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 18.dp, end = 18.dp, bottom = 34.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Share live location", fontSize = 19.sp, fontWeight = FontWeight.SemiBold, color = t.text)
            Text("$title sees you move on the map. It's encrypted like a message, so the server never sees a place.", fontSize = 14.sp, lineHeight = 20.sp, color = t.secondary)
            val time = java.text.DateFormat.getTimeInstance(java.text.DateFormat.SHORT)
            SharingChoice.entries.forEach { choice ->
                val shape = RoundedCornerShape(16.dp)
                Row(
                    Modifier.fillMaxWidth().height(54.dp).clip(shape).border(1.5.dp, t.line, shape)
                        .clickable {
                            val missing = missingPermissions(context)
                            if (missing.isEmpty()) start(choice) else { pending = choice; permissions.launch(missing) }
                        }
                        .padding(horizontal = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(if (choice == SharingChoice.UNTIL_STOPPED) "Until you stop" else choice.label, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text, modifier = Modifier.weight(1f))
                    Text(choice.untilMs()?.let { "until " + time.format(java.util.Date(it)) } ?: "you decide", fontSize = 13.5.sp, color = t.secondary)
                }
            }
            error?.let { Text(it, fontSize = 13.sp, color = t.danger) }
        }
    }
}


/**
 * Holding a bubble, as designed (and as on the iPhone): over a scrim, 170 dp
 * down and on the bubble's side, the reaction pill (each popping in), the
 * bubble lifted, and a card of actions with "Read by" at its top.
 */
@Composable
private fun MessageMenu(
    message: MessageView,
    polls: PollActions?,
    bubbleColor: Color,
    textColor: Color,
    shape: androidx.compose.ui.graphics.Shape,
    mine: String?,
    /** The words are there to choose from, instead of the actions. */
    selecting: Boolean,
    onDismiss: () -> Unit,
    onReact: (String) -> Unit,
    onMore: () -> Unit,
    actions: @Composable ColumnScope.() -> Unit,
) {
    HeldPage(onDismiss, message.outgoing) {
        val t = tones()
        val dark = isDark()
        // Reactions, popping in one after another.
        if (!selecting) Row(
            Modifier.shadow(20.dp, CircleShape).clip(CircleShape).background(heldSurface()).padding(5.dp),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val pops = CubicBezierEasing(0.3f, 1.6f, 0.5f, 1f)
            listOf("❤️", "😂", "👍", "😮", "😢", "🙏").forEachIndexed { i, emoji ->
                val pop = remember { Animatable(0.4f) }
                LaunchedEffect(Unit) { delay(i * 28L); pop.animateTo(1f, tween(340, easing = pops)) }
                Box(
                    Modifier.size(42.dp).graphicsLayer { scaleX = pop.value; scaleY = pop.value }
                        .clip(CircleShape).background(if (mine == emoji) Palette.Marigold.copy(alpha = if (dark) 0.16f else 0.42f) else Color.Transparent)
                        .clickable { onReact(emoji) }.semantics { contentDescription = "React with $emoji" },
                    contentAlignment = Alignment.Center,
                ) { Text(emoji, fontSize = 23.sp) }
            }
            val pop = remember { Animatable(0.4f) }
            LaunchedEffect(Unit) { delay(200); pop.animateTo(1f, tween(340, easing = pops)) }
            Box(
                Modifier.size(42.dp).graphicsLayer { scaleX = pop.value; scaleY = pop.value }
                    .clip(CircleShape).background(if (dark) Color(0xFF26262B) else Color(0xFFF1EFE8))
                    .clickable(onClick = onMore).semantics { contentDescription = "More reactions" },
                contentAlignment = Alignment.Center,
            ) { Icon(Glyphs.Plus, contentDescription = null, tint = t.text, modifier = Modifier.size(18.dp)) }
        }
        val poll = message.poll
        Box(
            Modifier.widthIn(max = if (poll == null && message.money == null) 300.dp else PollWidth).heldBubble(RoundedCornerShape(18.dp)).background(bubbleColor)
                .padding(horizontal = 12.dp, vertical = 9.dp),
        ) {
            if (selecting) SelectableWords(message.words(LocalProfiles.current, textColor), textColor)
            else if (poll != null) PollCard(
                poll,
                message,
                PollColors(bubbleColor, textColor, message.outgoing),
                remember { PressedLink() },
                polls,
                onLongPress = {},
                most = 3,
            ) {}
            else if (message.money != null) message.money?.let { MoneyCard(it, PollColors(bubbleColor, textColor, message.outgoing), null, polls?.me.orEmpty()) {} }
            else Text(
                if (message.text.isNotEmpty()) {
                    message.words(LocalProfiles.current, textColor)
                } else {
                    AnnotatedString(
                        when (message.attachments.firstOrNull()?.kind) {
                            null -> "Message"
                            com.qwantarc.messenger.core.AttachmentKind.VOICE -> "Voice message"
                            com.qwantarc.messenger.core.AttachmentKind.PHOTO -> if (message.attachments.size > 1) "${message.attachments.size} photos" else "Photo"
                            com.qwantarc.messenger.core.AttachmentKind.VIDEO -> "Video"
                            else -> "File"
                        },
                    )
                },
                color = textColor, fontSize = 16.sp, lineHeight = 22.sp, maxLines = 8, overflow = TextOverflow.Ellipsis,
            )
        }
        if (!selecting) HeldCard {
            if (message.outgoing && message.readBy.isNotEmpty()) {
                val profiles = LocalProfiles.current
                HeldNote("Read by ${message.readBy.joinToString(", ") { profiles.nameOf(it) }}")
            }
            actions()
        }
    }
}

// What a held message is lifted with, one that waits too (WaitingBubble.kt).

/** The chat, darker, and on the message's side of it what there is about that. A tap beside it all goes back. */
@Composable
internal fun HeldPage(onDismiss: () -> Unit, outgoing: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    ScreenDialog(onDismiss, lightBottom = false) {
        Box(
            Modifier.fillMaxSize().background(if (isDark()) Color.Black.copy(alpha = 0.5f) else Color(0xFF17171A).copy(alpha = 0.32f))
                .clickable(interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }, indication = null, onClick = onDismiss),
        ) {
            Column(
                // More actions than fit a small phone scroll.
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(start = 14.dp, end = 14.dp, top = 170.dp, bottom = 14.dp),
                horizontalAlignment = if (outgoing) Alignment.End else Alignment.Start,
                verticalArrangement = Arrangement.spacedBy(10.dp),
                content = content,
            )
        }
    }
}

@Composable
private fun heldSurface(): Color = if (isDark()) Color(0xFF18181B) else Color.White

/** The message itself, lifted. */
@Composable
internal fun Modifier.heldBubble(shape: androidx.compose.ui.graphics.Shape): Modifier {
    val lift = remember { Animatable(0.94f) }
    LaunchedEffect(Unit) { lift.animateTo(1.02f, tween(260, easing = CubicBezierEasing(0.2f, 0.9f, 0.3f, 1.2f))) }
    return graphicsLayer { scaleX = lift.value; scaleY = lift.value }.shadow(16.dp, shape).clip(shape)
}

/** What can be done about it. */
@Composable
internal fun HeldCard(content: @Composable ColumnScope.() -> Unit) {
    val card = remember { Animatable(0f) }
    LaunchedEffect(Unit) { card.animateTo(1f, tween(240, easing = CubicBezierEasing(0.2f, 0.9f, 0.3f, 1.1f))) }
    Column(
        Modifier.width(230.dp)
            .graphicsLayer {
                val p = card.value
                alpha = p
                val s = 0.92f + 0.08f * p
                scaleX = s; scaleY = s
                translationY = -6.dp.toPx() * (1 - p)
                transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0.5f, 0f)
            }
            .shadow(24.dp, RoundedCornerShape(18.dp)).clip(RoundedCornerShape(18.dp)).background(heldSurface()),
        content = content,
    )
}

/** Something to know about it, over what can be done. */
@Composable
internal fun HeldNote(text: String, title: String? = null) {
    val t = tones()
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        if (title != null) Text(title, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = t.secondary)
        Text(text, fontSize = 13.sp, color = t.secondary)
    }
    Box(Modifier.fillMaxWidth().height(1.dp).background(t.line))
}

@Composable
internal fun MenuAction(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, danger: Boolean = false, last: Boolean = false, onClick: () -> Unit) {
    val t = tones()
    val color = if (danger) t.danger else t.text
    Column {
        Row(
            Modifier.fillMaxWidth().height(46.dp).clickable(onClick = onClick).padding(horizontal = 16.dp).semantics { role = Role.Button },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, fontSize = 15.5.sp, color = color, modifier = Modifier.weight(1f))
            Icon(icon, contentDescription = null, tint = color.copy(alpha = 0.8f), modifier = Modifier.size(16.dp))
        }
        if (!last) Box(Modifier.fillMaxWidth().height(1.dp).background(t.line))
    }
}

/**
 * In place of the composer, in a chat this device fell behind in: it was away
 * longer than the server keeps messages and missed changes to the chat, so it
 * can't follow it any more. [comesBack]: another of our devices lets it back in.
 * Also for a chat from the backup ([restored]), which this device isn't in yet.
 */
@Composable
private fun FellBehindCard(direct: Boolean, comesBack: Boolean, restored: Boolean, startOver: suspend () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<String?>(null) }
    var working by remember { mutableStateOf(false) }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 8.dp).clip(RoundedCornerShape(20.dp)).background(t.surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(if (restored) "Back from your backup" else "This device fell behind", color = t.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        Text(
            when {
                restored && direct -> "Your messages are here. Carry on, and new ones go in this chat too."
                restored -> "Your messages are here. Ask someone in the group to add you again to carry on."
                direct && !comesBack ->
                    "It was away too long and missed changes to this chat. Start it again to carry on: what's here comes along."
                !comesBack ->
                    "It was away too long and missed changes to this group. Ask someone in it to remove you and add you again."
                direct ->
                    "It was away too long and missed changes to this chat. Open the app on another of your devices to let it back in, or start the chat again: what's here comes along."
                else ->
                    "It was away too long and missed changes to this group. Open the app on another of your devices to let it back in. If that doesn't help, ask someone in the group to remove you and add you again."
            },
            color = t.secondary, fontSize = 14.sp, lineHeight = 20.sp,
        )
        if (direct) {
            Button(enabled = !working, onClick = {
                working = true
                scope.launch {
                    try {
                        startOver()
                    } catch (e: Exception) {
                        problem = e.userMessage
                    } finally {
                        working = false
                    }
                }
            }) { Text(if (restored) "Carry on" else "Start again", fontWeight = FontWeight.SemiBold) }
        }
        problem?.let { Text(it, color = t.danger, fontSize = 13.sp) }
    }
}
