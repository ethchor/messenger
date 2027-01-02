package com.qwantarc.messenger.ui

import androidx.compose.ui.unit.Density
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.platform.LocalContext
import androidx.compose.animation.fadeIn
import androidx.compose.runtime.derivedStateOf
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.runtime.key
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.Animatable
import androidx.compose.ui.text.TextStyle
import kotlinx.coroutines.delay
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.scaleOut
import androidx.compose.animation.fadeOut
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.CenterAlignedTopAppBar
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.DisposableEffect
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.qwantarc.messenger.push.Push
import com.qwantarc.messenger.push.AndroidSaid
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.AppLock
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.CAMERA_TRAY
import com.qwantarc.messenger.media.MediaLimits
import com.qwantarc.messenger.media.MediaSide
import com.qwantarc.messenger.Phase
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.AppUpdate
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.SearchKind
import com.qwantarc.messenger.parseUsernames
import com.qwantarc.messenger.userMessage
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/** [onTurnOnLock] asks for the fingerprint, face or screen lock before app lock goes on. */
@Composable
fun MessengerUi(model: AppViewModel, lock: AppLock.State, onTurnOnLock: () -> Unit) {
    val state by model.state.collectAsStateWithLifecycle()
    CompositionLocalProvider(LocalProfiles provides state.profiles, LocalProfilePhotos provides state.profilePhotos, LocalGroupPhotos provides state.groupPhotos, LocalMyName provides state.account?.username, LocalToday provides today()) {
        // The splash sits over the app until the core is open and its
        // animation has played (about 1.2 s), then scales away.
        var timeUp by remember { mutableStateOf(false) }
        var gone by rememberSaveable { mutableStateOf(false) }
        LaunchedEffect(Unit) { delay(1250); timeUp = true }
        val canGo = timeUp && state.phase != Phase.Starting && state.phase !is Phase.Failed
        LaunchedEffect(canGo) { if (canGo) gone = true }
        Box(Modifier.fillMaxSize()) {
            // The server doesn't take this version any more.
            val tooOld = state.phase == Phase.Ready && state.update == AppUpdate.REQUIRED
            var reporting by remember { mutableStateOf<ReportTarget?>(null) }
            val report = remember(state.canReport) { if (state.canReport) { target: ReportTarget -> reporting = target } else null }
            CompositionLocalProvider(LocalReport provides report, LocalShowToast provides model::showToast, LocalToast provides state.toast, LocalPreviewPicture provides model::previewPicture, LocalFillPreview provides model::fillPreview) {
                // Anything open closes: it would be over the card.
                LaunchedEffect(tooOld) { if (tooOld) { model.closeToChats(); reporting = null } }
                key(tooOld) {
                    Box(if (tooOld) Modifier.clearAndSetSemantics {} else Modifier) { AsksBeforeLinks(model) { Screens(state, model, lock, onTurnOnLock) } }
                }
                reporting?.let { ReportSheet(it, state, model) { reporting = null } }
                AskAboutNotifications(state.phase, shown = gone && !tooOld, model)
                ToastPill()
            }
            if (tooOld) UpdateRequiredScreen()
            AnimatedVisibility(
                visible = !gone,
                enter = EnterTransition.None,
                exit = fadeOut(tween(450, easing = CubicBezierEasing(0.5f, 0f, 0.75f, 0f))) +
                    scaleOut(tween(450, easing = CubicBezierEasing(0.5f, 0f, 0.75f, 0f)), targetScale = 1.12f),
            ) {
                SplashScreen(
                    failure = (state.phase as? Phase.Failed)?.message,
                    slow = timeUp && state.phase == Phase.Starting,
                    retry = model::retryStart,
                )
            }
        }
    }
}

/**
 * Once, before Android asks: what notifications mean here. Only "Not now" is a
 * no. Android's own isn't theirs: their yes stands, and counts from when
 * Android allows them. Back is no answer, here or to Android.
 */
@Composable
private fun AskAboutNotifications(phase: Phase, shown: Boolean, model: AppViewModel) {
    val context = LocalContext.current
    val activity = context as? android.app.Activity
    var asking by remember(phase) { mutableStateOf(phase == Phase.Ready && !Push.isDecided(context)) }
    fun answer(yes: Boolean) {
        asking = false
        if (yes) activity?.let(Push::turnOn) else Push.decline(context)
    }
    fun sayWhere() = model.showToast("You can turn them on in Settings › Notifications")
    fun allowInAndroid() {
        runCatching { context.startActivity(Notifier.settingsIntent(context)) }
    }
    fun refusedOnce() = activity?.let(Notifier::wasRefusedOnce) == true
    // Since when Android has been asking, if it is.
    var askedAt by remember { mutableStateOf<Long?>(null) }
    var refusedBefore by rememberSaveable { mutableStateOf(false) }
    var saidNothing by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        val took = askedAt?.let { SystemClock.elapsedRealtime() - it } ?: Long.MAX_VALUE
        askedAt = null
        when (AndroidSaid.of(allowed, refusedBefore, refusedOnce(), took, againNothing = saidNothing)) {
            AndroidSaid.Yes -> answer(yes = true)
            AndroidSaid.No -> {
                answer(yes = true)
                sayWhere()
            }
            AndroidSaid.Nothing -> saidNothing = true
            AndroidSaid.NoByItself -> {
                answer(yes = true)
                allowInAndroid()
            }
        }
    }
    if (!shown || !asking) return
    NotificationPrompt(
        byGoogle = remember { Push.isGoogle(context, Push.likelyService(context)) },
        onTurnOn = {
            when {
                Notifier.allowed(context) -> answer(yes = true)
                // A second tap would cancel its question.
                askedAt != null -> Unit
                android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU -> {
                    askedAt = SystemClock.elapsedRealtime()
                    refusedBefore = refusedOnce()
                    ask.launch(android.Manifest.permission.POST_NOTIFICATIONS)
                }
                else -> {
                    answer(yes = true)
                    allowInAndroid()
                }
            }
        },
        onLater = {
            answer(yes = false)
            sayWhere()
        },
    )
}

@Composable
private fun Screens(state: UiState, model: AppViewModel, lock: AppLock.State, onTurnOnLock: () -> Unit) {
    when (val phase = state.phase) {
        Phase.Starting -> Box(Modifier.fillMaxSize())
        Phase.Onboarding -> OnboardingScreen(state, model)
        is Phase.RecoveryKey -> RecoveryKeyScreen(phase.key, state.busy, model = model, state = state, lock = lock, onTurnOnLock = onTurnOnLock, onConfirm = model::confirmRecoveryKeySaved)
        Phase.Ready -> {
            val place = rememberSaveable(saver = remember { ChatListPlace.saver(model) }) { ChatListPlace(model) }
            when {
                state.openConversationId != null && state.openThread != null -> ThreadScreen(state, model)
                // Nothing of one chat, such as an open menu, belongs in the next.
                state.openConversationId != null -> key(state.openConversationId) { ChatScreen(state, model) }
                // The tab roots, with the tab bar floating over their foot.
                else -> Box(Modifier.fillMaxSize()) {
                    var taking by remember { mutableStateOf<MediaSide?>(null) }
                    when {
                        state.mapOpen -> MapScreen(state, model)
                        state.expensesOpen -> ExpensesScreen(state, model)
                        state.settingsOpen -> SettingsScreen(state, model, lock, onTurnOnLock)
                        else -> ChatListScreen(state, model, place, lock.panicWipe) { taking = MediaSide.Camera }
                    }
                    MainTabBar(state, model, Modifier.align(Alignment.BottomCenter))
                    TakeForAChat(taking, { taking = it }, model)
                }
            }
        }
        is Phase.Failed -> Box(Modifier.fillMaxSize())
    }
    state.error?.let { message ->
        AlertDialog(
            onDismissRequest = model::dismissError,
            confirmButton = { TextButton(onClick = model::dismissError) { Text("OK") } },
            title = { Text("Something went wrong") },
            text = { Text(message) },
        )
    }
}

private val noAutocorrect = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)

/** The camera over the chats. Then it's asked which chat it's for. */
@Composable
private fun BoxScope.TakeForAChat(side: MediaSide?, onSide: (MediaSide?) -> Unit, model: AppViewModel) {
    val pickers = LocalPickers.current
    MediaSheet(
        side,
        onSide,
        free = MediaLimits.FILES,
        onTaken = { file, video ->
            onSide(null)
            model.tookForAChat(file, video)
        },
        onPhotos = {
            onSide(null)
            pickers.pickPhotosAndVideos(CAMERA_TRAY)
        },
        dims = true,
    )
}

/**
 * What's picked or looked for in the list of chats, and how far down one is.
 * A chat takes the list's place, and on the way back it's all as it was.
 */
private class ChatListPlace(model: AppViewModel) {
    var filter by mutableStateOf(ChatFilter.All)
    var chats = LazyListState()
        private set

    var searching by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
        private set

    /** Only messages with this, from the chips under the field. */
    var only by mutableStateOf<SearchKind?>(null)
        private set
    val wish get() = SearchWish(query.trim(), only)
    val found = MessageSearch(model, conversationId = null)

    /** A search scrolls by itself: it starts at its top, and the chats stay where they were. */
    val results = LazyListState()

    /** Whether the keyboard comes with it. */
    var typing = true

    fun look(words: String = query, only: SearchKind? = this.only) {
        if (!searching) typing = true
        searching = true
        query = words
        this.only = only
        results.requestScrollToItem(0)
    }

    fun endSearch() {
        searching = false
        query = ""
        only = null
    }

    companion object {
        /** For when the phone's look or language changes, and all is built again. */
        fun saver(model: AppViewModel) = listSaver<ChatListPlace, Any?>(
            save = { listOf(it.filter.name, it.chats.firstVisibleItemIndex, it.chats.firstVisibleItemScrollOffset, it.searching, it.query, it.only?.name) },
            restore = { was ->
                ChatListPlace(model).apply {
                    filter = ChatFilter.valueOf(was[0] as String)
                    chats = LazyListState(was[1] as Int, was[2] as Int)
                    if (was[3] as Boolean) look(was[4] as String, (was[5] as String?)?.let(SearchKind::valueOf))
                }
            },
        )
    }
}

/** [panicWipe]: triple-tapping the title erases this device. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ChatListScreen(state: UiState, model: AppViewModel, place: ChatListPlace, panicWipe: Boolean, onCamera: () -> Unit) {
    var menuOpen by remember { mutableStateOf(false) }
    var dialog by remember { mutableStateOf<String?>(null) }
    var menuFor by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf<ChatConfirm?>(null) }
    val filter = place.filter
    val searching = place.searching
    val wish = place.wish
    val found = place.found
    LaunchedEffect(found, wish) { found.start(wish) }
    // Pinned chats get cards of their own while nothing narrows the list.
    val showsPinned = filter == ChatFilter.All && !searching
    val pins = if (showsPinned) state.conversations.filter { it.pinned && !it.archived } else emptyList()
    val shown = state.conversations.filter { chat ->
        when {
            !searching -> filter.includes(chat) && !(showsPinned && chat.pinned)
            wish.only != null -> false
            // By name it finds the archived ones too.
            else -> if (wish.words.isEmpty()) !chat.archived else state.profiles.isCalled(chat, wish.words)
        }
    }
    val t = tones()
    if (filter != ChatFilter.All) BackHandler { place.filter = ChatFilter.All }
    if (searching) BackHandler(onBack = place::endSearch)
    val listState = if (searching) place.results else place.chats
    HidesKeyboard(place.results)
    // The first pinned card comes in above the list's first line. Left to
    // itself the list stays with that line, and the card is out of sight.
    val hadPins = remember { booleanArrayOf(pins.isNotEmpty()) }
    SideEffect {
        if (pins.isNotEmpty() && !hadPins[0] && listState.moved == 0) listState.requestScrollToItem(0)
        hadPins[0] = pins.isNotEmpty()
    }
    // Scrolled well down: the title shrinks out of the way.
    val farPx = with(LocalDensity.current) { 44.dp.toPx() }
    val scrolledFar by remember(listState) { derivedStateOf { listState.firstVisibleItemIndex > 0 || listState.firstVisibleItemScrollOffset > farPx } }
    val titleScale by androidx.compose.animation.core.animateFloatAsState(
        if (scrolledFar) 0.62f else 1f, tween(320, easing = CubicBezierEasing(0.2f, 0.85f, 0.2f, 1f)), label = "title",
    )

    if (state.waitsForAChat) {
        val chats = state.conversations.filter { it.active && !it.leaving }
        AlertDialog(
            onDismissRequest = model::dropWaiting,
            title = { Text("Send to") },
            text = {
                if (chats.isEmpty()) {
                    Text("Start a chat first, then send it photos.")
                } else {
                    LazyColumn {
                        items(chats, key = { it.id }) { chat ->
                            Text(
                                state.profiles.nameOf(chat),
                                style = MaterialTheme.typography.titleMedium,
                                modifier = Modifier.fillMaxWidth().clickable { model.sendWaiting(chat.id) }.padding(vertical = 12.dp),
                            )
                        }
                    }
                }
            },
            confirmButton = {},
            dismissButton = { TextButton(onClick = model::dropWaiting) { Text("Cancel") } },
        )
    }

    HeaderPage(moved = { listState.moved }, header = {
        // The big title, the round buttons, and the filter chips.
        Column(Modifier.fillMaxWidth().statusBarsPadding()) {
            if (searching) {
                // A message that was found takes the page, with the keyboard up or not.
                val keyboard = WindowInsets.ime
                val density = LocalDensity.current
                DisposableEffect(place) { onDispose { place.typing = keyboard.getBottom(density) > 0 } }
                SearchBar(
                    "Search names and messages", place.query, { place.look(words = it) },
                    Modifier.padding(start = 16.dp, end = 12.dp, top = 8.dp), typing = place.typing, onCancel = place::endSearch,
                )
                SearchChips(place.only, { place.look(only = it) }, Modifier.padding(top = 12.dp))
            } else Row(
                Modifier.fillMaxWidth().padding(start = 20.dp, end = 16.dp, top = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    "Chats",
                    style = displayStyle(34.sp),
                    color = t.text,
                    modifier = Modifier
                        .weight(1f)
                        .graphicsLayer {
                            transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0.5f)
                            scaleX = titleScale
                            scaleY = titleScale
                        }
                        .semantics { heading() }
                        .pointerInput(panicWipe) {
                            // Panic wipe: triple-tap the title.
                            if (!panicWipe) return@pointerInput
                            var count = 0
                            var last = 0L
                            detectTapGestures(onTap = {
                                val now = SystemClock.uptimeMillis()
                                count = if (now - last < 500) count + 1 else 1
                                last = now
                                if (count == 3) {
                                    count = 0
                                    model.wipeThisDevice()
                                }
                            })
                        },
                )
                RoundButton(Glyphs.Search, "Search chats") { place.look() }
                RoundButton(Glyphs.Camera, "Camera", onClick = onCamera)
                Box {
                    RoundButton(Glyphs.Plus, "New", filled = true) { menuOpen = true }
                    PopMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        PopMenuItem("New chat", Glyphs.Person, first = true, onClick = { menuOpen = false; dialog = "chat" })
                        PopMenuItem("New group", Glyphs.Group, onClick = { menuOpen = false; dialog = "group" })
                        if (!state.expensesTab) PopMenuItem("Expenses", Glyphs.Rupee, onClick = { menuOpen = false; model.openExpenses() })
                    }
                }
            }
            if (state.conversations.isNotEmpty() && !searching) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ChatFilter.entries.forEach { item ->
                        val count = when (item) {
                            ChatFilter.Unread, ChatFilter.Mentions -> state.conversations.count { item.includes(it) }
                            ChatFilter.Archived -> state.conversations.count { it.archived }
                            else -> 0
                        }
                        FilterChip(item.title, selected = filter == item, count = count) { place.filter = item }
                    }
                }
            }
            if (!state.online && !searching) {
                // As in a chat: the design's yellow pill.
                Row(
                    Modifier.padding(start = 14.dp, end = 14.dp, top = 10.dp).fillMaxWidth().height(40.dp)
                        .clip(CircleShape).background(Color(0xFFFFE3A3)),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Glyphs.Warning, contentDescription = null, tint = Color(0xFF5A3E00), modifier = Modifier.size(15.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("No connection. Messages send when you're back", color = Color(0xFF5A3E00), fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }) { top ->
        // Words lie on plain ground.
        if (searching) Box(Modifier.matchParentSize().background(t.home)) else HomeGround(Modifier.matchParentSize())
        Column(Modifier.fillMaxSize()) {
            if (state.conversations.isEmpty()) {
                EmptyState(
                    Illustration.Chats,
                    title = "No chats yet",
                    accent = "yet",
                    text = "Start one with someone's username. They need to have opened Qchat once.",
                    modifier = Modifier.padding(top),
                ) {
                    MarigoldButton("New chat") { dialog = "chat" }
                }
            } else {
                LazyColumn(
                    Modifier.fillMaxSize(),
                    state = listState,
                    contentPadding = remember(top) { top.withBottom(120.dp) },
                    // While searching, the last is a chat or a message that was found.
                    verticalArrangement = if (searching) Arrangement.Top else LastAtFoot,
                ) {
                    // Only the recovery key gets a card: it's urgent. The
                    // design has no other tips on the list.
                    val tip = currentTip(state, model.dismissedTips)
                    if (tip == ChatListTip.RecoveryKey && !searching) {
                        item(key = "tip") {
                            TipCard(tip, Modifier.padding(horizontal = 16.dp, vertical = 6.dp), onOpenSettings = model::openSettings) {
                                model.dismissTip(tip.id)
                            }
                        }
                    }
                    if (state.showsUpdateCard && !searching) {
                        item(key = "update") {
                            UpdateCard(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp), onClose = model::closeUpdateCard)
                        }
                    }
                    if (pins.isNotEmpty()) {
                        item(key = "pinned-title") {
                            Row(
                                Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 10.dp),
                                verticalAlignment = Alignment.Bottom,
                            ) {
                                Text("Pinned", style = displayStyle(22.sp), color = t.text, modifier = Modifier.weight(1f).semantics { heading() })
                                Text("Hold a chat to pin it", fontSize = 13.5.sp, color = t.secondary)
                            }
                        }
                        item(key = "pinned") {
                            PinnedCards(pins, state, onOpen = { model.openChat(it) }, onLongClick = { menuFor = "pin:" + it.id }) { chat ->
                                ChatActionsMenu(
                                    chat,
                                    expanded = menuFor == "pin:" + chat.id,
                                    live = state.sharedLocations.any { it.conversationId == chat.id },
                                    model = model,
                                    onConfirm = { confirm = it },
                                    onDismiss = { menuFor = null },
                                )
                            }
                        }
                    }
                    if (searching) {
                        if (shown.isNotEmpty()) item(key = "chats-title") { FoundHeading("Chats", first = true, below = 4.dp) }
                    } else item(key = "title") {
                        Text(
                            filter.listTitle,
                            style = displayStyle(22.sp),
                            color = t.text,
                            modifier = Modifier.padding(start = 20.dp, top = if (pins.isEmpty()) 0.dp else 6.dp, bottom = 6.dp).semantics { heading() },
                        )
                    }
                    items(shown, key = { it.id }) { conversation ->
                        Box(Modifier.padding(horizontal = if (searching) 0.dp else 8.dp).animateItem()) {
                            SwipeRow(
                                readLabel = if (conversation.unread > 0u || conversation.markedUnread) "Read" else "Unread",
                                archiveLabel = if (conversation.archived) "Unarchive" else "Archive",
                                onRead = { model.setRead(conversation.id, conversation.unread > 0u || conversation.markedUnread) },
                                onArchive = { model.setArchived(conversation.id, !conversation.archived) },
                            ) {
                                if (searching) {
                                    FoundChatRow(conversation, wish.words, onLongClick = { menuFor = conversation.id }) { model.openChat(conversation) }
                                } else {
                                    ConversationRow(conversation, onLongClick = { menuFor = conversation.id }) { model.openChat(conversation) }
                                }
                            }
                            ChatActionsMenu(
                                conversation,
                                expanded = menuFor == conversation.id,
                                live = state.sharedLocations.any { it.conversationId == conversation.id },
                                model = model,
                                onConfirm = { confirm = it },
                                onDismiss = { menuFor = null },
                            )
                        }
                    }
                    if (searching && found.hits.isNotEmpty()) {
                        item(key = "messages-title") { FoundHeading("Messages", first = shown.isEmpty()) }
                        messageHits(found, chatOf = { hit -> state.conversations.firstOrNull { it.id == hit.conversationId } }, onOpen = model::go)
                    }
                    // Not before it has looked once: the stickers would only flash up.
                    val nothingElse = if (searching) found.hits.isEmpty() && (wish.isEmpty || !found.wish.isEmpty) else pins.isEmpty()
                    val filterEmpty = shown.isEmpty() && nothingElse
                    if (filterEmpty) {
                        // Nothing under this filter: the stickers and words in
                        // the middle, the lock line at the foot.
                        item(key = "empty") {
                            Column(Modifier.fillParentMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                                Spacer(Modifier.weight(1f))
                                Box(Modifier.size(170.dp, 122.dp)) {
                                    ShapeSticker(ShapeKind.Bubble, Modifier.align(Alignment.BottomStart).offset(x = 14.dp), size = 122.dp, delayMs = 20)
                                    ShapeSticker(ShapeKind.Heart, Modifier.align(Alignment.TopEnd).offset(x = (-7).dp, y = 3.dp), size = 51.dp, delayMs = 220)
                                    ShapeSticker(ShapeKind.Sparkle, Modifier.offset(y = 7.dp), size = 27.dp, delayMs = 340, phase = -1f)
                                }
                                Text(
                                    when {
                                        wish.isEmpty -> filter.emptyText
                                        found.wish != wish -> ""
                                        else -> found.note ?: wish.nothing("chats or messages")
                                    },
                                    color = t.secondary,
                                    fontSize = 15.sp,
                                    modifier = Modifier.fillMaxWidth().padding(top = 14.dp, start = 20.dp, end = 20.dp),
                                    textAlign = TextAlign.Center,
                                )
                                Spacer(Modifier.weight(1f))
                                if (!searching) PrivacyLine(Modifier.padding(bottom = 102.dp)) { dialog = "privacy" }
                            }
                        }
                    }
                    if (!filterEmpty && !searching) item(key = "footer") {
                        Column(Modifier.fillMaxWidth().padding(top = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            if (filter == ChatFilter.Archived) {
                                Text("Archived chats stay here when new messages come.", color = t.secondary, fontSize = 13.sp)
                                Spacer(Modifier.height(8.dp))
                            }
                            PrivacyLine { dialog = "privacy" }
                        }
                    }
                }
            }
        }
    }

    confirm?.let { ChatConfirmDialog(it, model) { confirm = null } }
    when (dialog) {
        "chat" -> NewChatScreen(state, model) { dialog = null }
        "group" -> NewGroupScreen(state, model) { dialog = null }
        "privacy" -> PrivacySheet(state) { dialog = null }
    }
}

/** The chips over the chat list. */
enum class ChatFilter(val title: String, val listTitle: String, val emptyText: String) {
    All("All", "Everyone", "No chats here yet."),
    Unread("Unread", "Unread", "All caught up. Go do something fun."),
    Mentions("Mentions", "Mentions", "Nobody needs you right now."),
    Groups("Groups", "Groups", "No groups yet. Tap + to start one."),
    Archived("Archived", "Archived", "Nothing archived. Swipe a chat left to tuck it away."),
    ;

    fun includes(chat: ConversationSummary): Boolean = when (this) {
        All -> !chat.archived
        Unread -> !chat.archived && (chat.unread > 0u || chat.markedUnread)
        // Archived ones too: there's something for you in them.
        Mentions -> chat.unreadForUs > 0u
        Groups -> !chat.archived && chat.kind == ConversationKind.GROUP
        Archived -> chat.archived
    }
}

@Composable
@OptIn(ExperimentalFoundationApi::class)
private fun ConversationRow(conversation: ConversationSummary, onLongClick: () -> Unit, onClick: () -> Unit) {
    val scale = androidx.compose.ui.platform.LocalDensity.current.fontScale
    val largest = scale >= 1.6f
    val lastMessage = conversation.lastMessage
    val muted = conversation.mutedUntilMs != null
    val profiles = LocalProfiles.current
    val name = profiles.nameOf(conversation)
    // How someone is: their status's emoji, behind their name.
    val mood = if (conversation.kind == ConversationKind.DIRECT) profiles.statusOf(conversation.title)?.emoji.orEmpty() else ""
    val draft = conversation.draftInList
    val preview = draft?.takeUnless { conversation.leaving || conversation.locked } ?: profiles.lastWords(conversation)
    val t = tones()
    val unread = conversation.unread > 0u
    val callsElsewhere by com.qwantarc.messenger.calls.Calls.elsewhere.collectAsStateWithLifecycle()
    // A locked chat keeps this to itself too.
    val callGoingOn = !conversation.locked && callsElsewhere[conversation.id]?.state == com.qwantarc.messenger.core.CallState.OPEN
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(20.dp))
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = if (largest) Alignment.Top else Alignment.CenterVertically,
    ) {
        // Large text, as designed: names and previews get two lines, avatars
        // grow, and at the largest sizes the time drops below the name.
        ChatAvatar(conversation, size = (54 * scale.coerceAtMost(1.33f)).toInt(), stamp = true)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            if (largest) {
                Text(
                    if (mood.isEmpty()) name else "$name $mood", color = t.text, fontSize = 17.sp, fontWeight = FontWeight.SemiBold,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    shortTime(conversation.lastActivityMs, LocalToday.current), fontSize = 13.sp,
                    fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (unread) MaterialTheme.colorScheme.primary else t.secondary,
                )
            } else Row(verticalAlignment = Alignment.CenterVertically) {
              Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    name,
                    color = t.text,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (mood.isNotEmpty()) Text(mood, fontSize = 14.sp, maxLines = 1, modifier = Modifier.padding(start = 6.dp))
                if (conversation.locked) Icon(Glyphs.Lock, null, Modifier.padding(start = 6.dp).size(13.dp), tint = t.secondary)
                if (muted) Icon(Glyphs.BellSlash, null, Modifier.padding(start = 6.dp).size(13.dp), tint = t.secondary)
                if (conversation.blocked) Icon(Glyphs.Hand, null, Modifier.padding(start = 6.dp).size(13.dp), tint = t.secondary)
                if (conversation.pinned) Icon(Glyphs.Pin, null, Modifier.padding(start = 6.dp).size(13.dp), tint = t.secondary)
                // A locked chat keeps this to itself too.
                if (conversation.later > 0u && !conversation.locked) {
                    Icon(
                        Glyphs.Clock,
                        if (conversation.laterStuck) "A message didn't go out" else "A message waits to go out",
                        Modifier.padding(start = 6.dp).size(13.dp),
                        tint = if (conversation.laterStuck) t.danger else t.secondary,
                    )
                }
              }
                Spacer(Modifier.width(8.dp))
                Text(
                    shortTime(conversation.lastActivityMs, LocalToday.current),
                    fontSize = 13.sp,
                    fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (unread) MaterialTheme.colorScheme.primary else t.secondary,
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.heightIn(min = 24.dp)) {
                if (callGoingOn) {
                    Icon(Glyphs.Phone, contentDescription = null, tint = t.typing, modifier = Modifier.size(15.dp))
                    Spacer(Modifier.width(6.dp))
                }
                Text(
                    buildAnnotatedString {
                        if (draft != null && !callGoingOn && !conversation.leaving) {
                            withStyle(SpanStyle(color = t.danger, fontWeight = FontWeight.SemiBold)) { append("Draft: ") }
                        }
                        append(if (callGoingOn) "Call going on: tap to join" else preview)
                    },
                    fontSize = 15.sp,
                    fontWeight = if (unread || callGoingOn) FontWeight.SemiBold else FontWeight.Normal,
                    fontStyle = if (lastMessage == null && draft == null && !callGoingOn) FontStyle.Italic else FontStyle.Normal,
                    color = if (callGoingOn) t.typing else if (unread) t.text else t.secondary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                // In a muted chat too: it's for you.
                if (conversation.unreadForUs > 0u) {
                    MentionBadge(conversation.unreadForUs.toInt())
                    Spacer(Modifier.width(6.dp))
                }
                // Muted chats count in grey.
                if (unread) {
                    UnreadBadge(conversation.unread.toInt(), muted = muted)
                } else if (conversation.markedUnread) {
                    Box(
                        Modifier
                            .size(13.dp)
                            .background(Palette.Marigold, CircleShape)
                            .border(1.5.dp, Palette.Ink, CircleShape)
                            .semantics { contentDescription = "Marked unread" },
                    )
                }
            }
        }
    }
}

/**
 * Someone's avatar: the drawing they picked, or the first letter of their
 * name, on the pastel of their ink. A [stamp] is a rounded square with an
 * outline, as in the chat list and headers. A chat's is a [ChatAvatar].
 */
@Composable
fun Avatar(name: String, size: Int = 44, stamp: Boolean = false) {
    val profiles = LocalProfiles.current
    AvatarFace(avatarDrawing(profiles[name]?.avatar), inkFor(name, profiles), initialOf(profiles.nameOf(name)), size, stamp, LocalProfilePhotos.current[name])
}

/** A drawing, or a letter, on an ink's pastel; round, or a stamp. */
@Composable
fun AvatarFace(drawing: AvatarDrawing?, ink: Ink, letter: String, size: Int, stamp: Boolean, photo: String? = null) {
    val shape = if (stamp) RoundedCornerShape((size / 3f).dp) else CircleShape
    val outline = if (stamp) Modifier.border(1.5.dp, tones().stampLine, shape) else Modifier
    val bitmap = photo?.let { ProfilePhotoCache.bitmap(it) }
    if (bitmap != null) {
        androidx.compose.foundation.Image(
            bitmap, contentDescription = null,
            contentScale = androidx.compose.ui.layout.ContentScale.Crop,
            modifier = Modifier.size(size.dp).clip(shape).then(outline),
        )
        return
    }
    if (drawing != null) {
        Box(Modifier.size(size.dp).then(outline)) {
            AvatarArt(drawing, ink.pastel, Modifier.size(size.dp), stamp = stamp)
        }
        return
    }
    Box(
        Modifier.size(size.dp).clip(shape).background(ink.pastel).then(outline),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            letter,
            color = ink.light,
            fontWeight = if (stamp) FontWeight.SemiBold else FontWeight.Medium,
            fontSize = (size * if (stamp) 0.36 else 0.44).sp,
        )
    }
}

/** One under the other, but with room to spare the last is at the foot of the screen: who can read the chats. */
private object LastAtFoot : Arrangement.Vertical {
    override fun Density.arrange(totalSize: Int, sizes: IntArray, outPositions: IntArray) {
        var y = 0
        sizes.forEachIndexed { i, size ->
            outPositions[i] = if (i == sizes.lastIndex) maxOf(y, totalSize - size) else y
            y += size
        }
    }
}

/** The suggestion worth showing now, if any. */
private fun currentTip(state: UiState, dismissed: Set<String>): ChatListTip? =
    ChatListTip.entries.filter { it.id !in dismissed }.firstOrNull { tip ->
        when (tip) {
            ChatListTip.RecoveryKey -> state.unconfirmedRecoveryKey != null
            ChatListTip.Avatar -> state.myProfile == null
            ChatListTip.SafetyNumbers -> state.conversations.any { it.kind == ConversationKind.DIRECT && it.active }
        }
    }

private class TipText(val illustration: Illustration?, val title: String, val text: String, val button: String)

@Composable
private fun TipCard(tip: ChatListTip, modifier: Modifier, onOpenSettings: () -> Unit, onDismiss: () -> Unit) {
    val words = when (tip) {
        ChatListTip.RecoveryKey -> TipText(
            Illustration.Key,
            "Write down your recovery key",
            "Your only way back in on a new device.",
            "Show it",
        )
        ChatListTip.Avatar -> TipText(
            null,
            "Pick an avatar",
            "A drawing and an ink your chats will see.",
            "Choose",
        )
        ChatListTip.SafetyNumbers -> TipText(
            Illustration.Safety,
            "Check your safety numbers",
            "Compare in person: if they match, nobody's in the middle.",
            "Show me",
        )
    }
    val ink = LocalAppearance.current.ink
    val illustration = words.illustration
    HelperCard(
        art = {
            if (illustration == null) {
                AvatarTrio(listOf(AvatarDrawing.Fox, AvatarDrawing.Panda, AvatarDrawing.Cat), ink.pastel)
            } else {
                IllustrationArt(illustration, Modifier.fillMaxSize())
            }
        },
        title = words.title,
        text = words.text,
        modifier = modifier,
        onDismiss = onDismiss,
    ) {
        FilledTonalButton(
            onClick = onOpenSettings,
            colors = ButtonDefaults.filledTonalButtonColors(
                containerColor = MaterialTheme.colorScheme.primary.copy(alpha = 0.13f),
                contentColor = MaterialTheme.colorScheme.primary,
            ),
            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 0.dp),
            modifier = Modifier.padding(top = 4.dp).height(30.dp),
        ) { Text(words.button, style = MaterialTheme.typography.labelLarge) }
    }
}

/** "14:05" today, "12 Oct" otherwise. What stays on screen passes [LocalToday], to be drawn again when that's over. */
fun shortTime(milliseconds: Long, today: LocalDate = LocalDate.now()): String {
    val zone = ZoneId.systemDefault()
    val time = Instant.ofEpochMilli(milliseconds).atZone(zone)
    return if (time.toLocalDate() == today) {
        hourAndMinute(time)
    } else {
        shortDay(time)
    }
}


/**
 * A chat row you can swipe: right for read or unread (lavender), left to
 * archive (marigold). Past the line it acts on release, with a tick.
 */
@Composable
private fun SwipeRow(readLabel: String, archiveLabel: String, onRead: () -> Unit, onArchive: () -> Unit, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val dx = remember { Animatable(0f) }
    val density = LocalDensity.current
    val trigger = with(density) { 84.dp.toPx() }
    val haptics = LocalHapticFeedback.current
    var armed by remember { mutableStateOf(false) }
    Box(Modifier.clip(RoundedCornerShape(20.dp))) {
        val v = dx.value
        if (v > 0f) Row(
            Modifier.matchParentSize().background(Palette.VanishAccent.copy(alpha = (v / with(density) { 40.dp.toPx() }).coerceIn(0f, 1f))).padding(start = 22.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Glyphs.Envelope, null, tint = Palette.Ink, modifier = Modifier.size(18.dp).graphicsLayer { val s = if (v > trigger) 1.25f else 1f; scaleX = s; scaleY = s })
            Spacer(Modifier.width(8.dp))
            Text(readLabel, fontSize = 14.sp, fontWeight = FontWeight.Bold, color = Palette.Ink)
        }
        if (v < 0f) Row(
            Modifier.matchParentSize().background(Palette.Marigold.copy(alpha = (-v / with(density) { 40.dp.toPx() }).coerceIn(0f, 1f))).padding(end = 22.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.End,
        ) {
            Icon(Glyphs.Archive, null, tint = Palette.Ink, modifier = Modifier.size(18.dp).graphicsLayer { val s = if (-v > trigger) 1.25f else 1f; scaleX = s; scaleY = s })
            Spacer(Modifier.width(8.dp))
            Text(archiveLabel, fontSize = 14.sp, fontWeight = FontWeight.Bold, color = Palette.Ink)
        }
        Box(
            Modifier
                .graphicsLayer { translationX = dx.value }
                // Clear over the grid; solid only while swiped, over the actions.
                .background(if (dx.value != 0f) tones().home else Color.Transparent)
                .pointerInput(Unit) {
                    detectHorizontalDragGestures(
                        onDragEnd = {
                            val end = dx.value
                            if (end > trigger) onRead()
                            if (end < -trigger) onArchive()
                            armed = false
                            scope.launch { dx.animateTo(0f, spring(dampingRatio = 0.55f, stiffness = Spring.StiffnessMediumLow)) }
                        },
                        onDragCancel = { scope.launch { dx.animateTo(0f, spring(dampingRatio = 0.55f)) } },
                    ) { change, amount ->
                        change.consume()
                        val maxR = with(density) { 110.dp.toPx() }
                        val maxL = with(density) { 130.dp.toPx() }
                        scope.launch { dx.snapTo((dx.value + amount).coerceIn(-maxL, maxR)) }
                        val now = kotlin.math.abs(dx.value) > trigger
                        if (now != armed) { armed = now; if (now) haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove) }
                    }
                },
        ) { content() }
    }
}

/** FNV-1a, 32-bit, over the UTF-8 bytes: the same number the iPhone gets. */
private fun fnv1a(text: String): UInt {
    var hash = 2_166_136_261u
    for (byte in text.encodeToByteArray()) {
        hash = hash xor byte.toUByte().toUInt()
        hash *= 16_777_619u
    }
    return hash
}

/**
 * With no colour picked for a pinned chat's card: a group's colour; a
 * person's ink, if they picked one; else one steady for the chat, not its
 * place in the row (FNV-1a over the id, as on the iPhone).
 */
internal fun automaticCardColour(chat: ConversationSummary, profiles: Profiles): Color {
    val colors = listOf(0xFFF4A6D0, 0xFF5DC584, 0xFFFFD23F, 0xFFC9BDFF, 0xFFFFB48A)
    val ink = if (chat.kind == ConversationKind.DIRECT) Ink.byId(profiles[chat.title]?.ink) else null
    return chat.groupColour?.card ?: ink?.card ?: Color(colors[(fnv1a(chat.id) % colors.size.toUInt()).toInt()])
}

/** What's on its card: what was picked for it, else the shape that says how it's doing. [live]: someone in it shares where they are. */
internal fun cardIcon(chat: ConversationSummary, live: Boolean): CardIcon = CardIcon.of(chat.icon) ?: CardIcon.Drawing(
    when {
        live -> ShapeKind.Squiggle
        chat.mutedUntilMs != null -> ShapeKind.Moon
        chat.unread > 0u -> ShapeKind.Bolt
        chat.kind == ConversationKind.GROUP -> ShapeKind.Clover
        else -> ShapeKind.Heart
    },
)

/** Pinned chats as big coloured cards, each with the shape that says how it's doing, or the icon picked for it. */
@Composable
@OptIn(ExperimentalFoundationApi::class)
private fun PinnedCards(
    chats: List<ConversationSummary>,
    state: UiState,
    onOpen: (ConversationSummary) -> Unit,
    onLongClick: (ConversationSummary) -> Unit,
    menu: @Composable (ConversationSummary) -> Unit,
) {
    val context = LocalContext.current
    val me = remember(state.sharedLocations) { lastKnownLocation(context) }
    val today = LocalToday.current
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        chats.take(5).forEachIndexed { i, chat ->
            val bg = CardColour.of(chat.cardColour)?.color ?: automaticCardColour(chat, state.profiles)
            val sharing = state.sharedLocations.firstOrNull { it.conversationId == chat.id }
            val live = sharing != null
            val muted = chat.mutedUntilMs != null
            val unread = chat.unread > 0u
            val icon = cardIcon(chat, live)
            val last = chat.lastMessage
            val preview = when {
                chat.locked -> "Locked chat"
                chat.draftInList != null -> "Draft: ${chat.draftInList}"
                last == null -> if (chat.active) "No messages yet" else "This chat has ended"
                chat.kind == ConversationKind.GROUP && !chat.lastSender.isNullOrEmpty() -> "${state.profiles.nameOf(chat.lastSender!!)}: $last"
                else -> last
            }
            val enter = remember { Animatable(0f) }
            LaunchedEffect(Unit) { delay(i * 60L); enter.animateTo(1f, tween(340, easing = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f))) }
            Box {
                Box(
                    Modifier
                        .graphicsLayer { alpha = enter.value; val s = 0.94f + 0.06f * enter.value; scaleX = s; scaleY = s; translationY = (1 - enter.value) * 6.dp.toPx() }
                        .size(172.dp)
                        .clip(RoundedCornerShape(26.dp))
                        .background(bg)
                        .combinedClickable(onClick = { onOpen(chat) }, onLongClick = { onLongClick(chat) })
                        .semantics(mergeDescendants = true) { contentDescription = state.profiles.nameOf(chat) + (if (unread) ", ${chat.unread} unread" else "") + (if (chat.unreadForUs > 0u) ", ${chat.unreadForUs} for you" else "") + (if (muted) ", muted" else "") + ". " + preview },
                ) {
                    key(icon) {
                        CardSticker(icon, Modifier.align(Alignment.TopEnd).padding(10.dp), size = 58.dp, delayMs = 150 + i * 80, phase = i * -0.7f)
                    }
                    Column(Modifier.fillMaxSize().padding(14.dp), verticalArrangement = Arrangement.SpaceBetween) {
                        Box {
                            Box(Modifier.border(1.5.dp, Palette.Ink, RoundedCornerShape(17.dp))) {
                                ChatAvatar(chat, size = 52, stamp = true)
                            }
                            if (unread) {
                                Box(
                                    Modifier.align(Alignment.TopEnd).offset(x = 9.dp, y = (-9).dp)
                                        .border(2.5.dp, bg, CircleShape).padding(2.5.dp)
                                        .defaultMinSize(minWidth = 24.dp, minHeight = 24.dp).clip(CircleShape).background(Palette.Ink).padding(horizontal = 7.dp),
                                    contentAlignment = Alignment.Center,
                                ) { Text((if (chat.unreadForUs > 0u) "@ " else "") + chat.unread, fontSize = 12.5.sp, fontWeight = FontWeight.Bold, color = Color.White) }
                            }
                            if (live) Box(Modifier.align(Alignment.BottomEnd).offset(6.dp, 6.dp).graphicsLayer { scaleX = 2.2f; scaleY = 2.2f }) { PingDot() }
                        }
                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Text(state.profiles.nameOf(chat), style = displayStyle(20.sp), color = Palette.Ink, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            if (live) Row(verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.size(7.dp).clip(CircleShape).background(Color(0xFF1F7A45)))
                                Spacer(Modifier.width(5.dp))
                                Text(liveAwayText(sharing, me), fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, color = Palette.Ink)
                            }
                            // The moon says a chat is muted. With another icon, a small bell does.
                            val bell = muted && CardIcon.of(chat.icon) != null
                            Text(
                                buildAnnotatedString {
                                    if (bell) { appendInlineContent("bell"); append(" ") }
                                    withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(shortTime(chat.lastActivityMs, today)) }
                                    append(" · $preview")
                                },
                                fontSize = 13.5.sp, lineHeight = 17.sp, color = Palette.Ink.copy(alpha = 0.82f),
                                maxLines = if (live) 1 else 2, overflow = TextOverflow.Ellipsis,
                                inlineContent = mapOf(
                                    "bell" to InlineTextContent(Placeholder(13.sp, 13.sp, PlaceholderVerticalAlign.TextCenter)) {
                                        Icon(Glyphs.BellSlash, contentDescription = null, tint = Palette.Ink.copy(alpha = 0.82f), modifier = Modifier.fillMaxSize())
                                    },
                                ),
                            )
                        }
                    }
                }
                menu(chat)
            }
        }
    }
}


/** Shows a short confirmation pill (the view model's toast). */
val LocalShowToast = androidx.compose.runtime.staticCompositionLocalOf<(String) -> Unit> { {} }

/**
 * Over the app while a locked chat checks it's you: a dark card with a
 * lock, then a green tick and "Unlocked". [state]: null hidden, false checking, true unlocked.
 */
@Composable
fun ChatUnlockCard(state: Boolean?) {
    AnimatedVisibility(visible = state != null, enter = fadeIn(), exit = fadeOut()) {
        var shown by remember { mutableStateOf(false) }
        if (state != null) shown = state
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.35f)).clickable(enabled = false) {}, contentAlignment = Alignment.Center) {
            Column(
                Modifier.size(168.dp).clip(RoundedCornerShape(34.dp)).background(Color(0xDB1C1C1E))
                    .semantics(mergeDescendants = true) { contentDescription = if (shown) "Unlocked" else "Checking it's you" },
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Icon(
                    if (shown) Glyphs.Checked else Glyphs.Lock, contentDescription = null,
                    tint = if (shown) Color(0xFF5DD08A) else Color.White, modifier = Modifier.size(48.dp),
                )
                Spacer(Modifier.height(12.dp))
                Text(if (shown) "Unlocked" else "Unlock", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Color.White)
            }
        }
    }
}
