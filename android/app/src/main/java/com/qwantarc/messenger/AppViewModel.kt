package com.qwantarc.messenger

import com.qwantarc.messenger.core.BackupStatus
import android.app.Application
import android.content.Context
import android.net.Uri
import androidx.core.content.pm.PackageInfoCompat
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.calls.SentSound
import com.qwantarc.messenger.core.AppUpdate
import com.qwantarc.messenger.core.AppVersions
import com.qwantarc.messenger.core.updateFor
import com.qwantarc.messenger.core.AccountInfo
import com.qwantarc.messenger.core.AttachmentKind
import com.qwantarc.messenger.core.AttachmentState
import com.qwantarc.messenger.core.AttachmentView
import com.qwantarc.messenger.core.ChatCheck
import com.qwantarc.messenger.core.Connector
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.GroupPicture
import com.qwantarc.messenger.core.Invite
import com.qwantarc.messenger.core.LinkCheck
import com.qwantarc.messenger.core.Draft
import com.qwantarc.messenger.core.LaterMessage
import com.qwantarc.messenger.core.LinkDraft
import com.qwantarc.messenger.core.LinkSite
import com.qwantarc.messenger.core.LinkedDevice
import com.qwantarc.messenger.core.LocationShare
import com.qwantarc.messenger.core.MemberView
import com.qwantarc.messenger.core.CallInfo
import com.qwantarc.messenger.core.MessageInfo
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.ExpenseHome
import com.qwantarc.messenger.core.ExpenseList
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.MoneyView
import com.qwantarc.messenger.core.NewExpense
import com.qwantarc.messenger.core.PaymentView
import com.qwantarc.messenger.ui.MoneyActions
import com.qwantarc.messenger.ui.ProfilePhotoCache
import com.qwantarc.messenger.ui.SearchWish
import com.qwantarc.messenger.core.MessengerException
import com.qwantarc.messenger.core.NewAttachment
import com.qwantarc.messenger.core.NewGroupPicture
import com.qwantarc.messenger.core.NewPreview
import com.qwantarc.messenger.core.NotificationLevel
import com.qwantarc.messenger.core.PersonProfile
import com.qwantarc.messenger.core.PersonStatus
import com.qwantarc.messenger.core.PrivacySettings
import com.qwantarc.messenger.core.ReportReason
import com.qwantarc.messenger.core.SafetyNumber
import com.qwantarc.messenger.core.SavedMessage
import com.qwantarc.messenger.core.SearchPage
import com.qwantarc.messenger.core.SendOptions
import com.qwantarc.messenger.core.SharedKind
import com.qwantarc.messenger.core.SharedPage
import com.qwantarc.messenger.core.SharedLocation
import com.qwantarc.messenger.core.SyncReport
import com.qwantarc.messenger.core.mutedForever
import com.qwantarc.messenger.media.AttachmentTray
import com.qwantarc.messenger.media.MediaFiles
import com.qwantarc.messenger.media.Preparation
import com.qwantarc.messenger.media.VoiceNote
import com.qwantarc.messenger.media.VoicePlayer
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Push
import com.qwantarc.messenger.push.Reminders
import com.qwantarc.messenger.ui.Appearance
import com.qwantarc.messenger.ui.AvatarDrawing
import com.qwantarc.messenger.ui.EmojiCatalog
import com.qwantarc.messenger.ui.GroupLook
import com.qwantarc.messenger.ui.Ink
import com.qwantarc.messenger.ui.Mentionable
import com.qwantarc.messenger.ui.NewPoll
import com.qwantarc.messenger.ui.PollActions
import com.qwantarc.messenger.ui.ReportTarget
import com.qwantarc.messenger.ui.dayAndTimeWithin
import com.qwantarc.messenger.ui.nameOf
import java.io.File
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** The Android emulator reaches a server running on the host machine here. */
const val DEFAULT_SERVER_URL = "https://qchat.qwantarc.com"

private val DEFAULT_PRIVACY = PrivacySettings(readReceipts = true, typingIndicators = true)

sealed interface Phase {
    data object Starting : Phase
    data object Onboarding : Phase
    data class RecoveryKey(val key: String) : Phase
    data object Ready : Phase
    data class Failed(val message: String) : Phase
}

/** Said on a video call that goes ahead without our camera. */
const val NO_CAMERA = "Your camera is off: allow it for Qchat in Android settings"

/** The tray key of the chat list's camera button: its shots wait for a chat. */
const val CAMERA_TRAY = "camera"

/** What Claude may see and do on one computer. */
data class ConnectorChoice(val chats: Set<String> = emptySet(), val maySend: Boolean = false, val withEarlier: Boolean = true)

/** Where a notification leads: a chat, and what to show in it. */
data class Destination(
    val conversationId: String,
    val thread: String? = null,
    /** To the chat's end, where its messages to send later are. */
    val waiting: Boolean = false,
    /** To this message, in [thread] if that's set. */
    val message: String? = null,
)

/** The message to bring into view in the open chat or thread. */
class Focus(val messageId: String)

/** What the open chat shows when that isn't its latest messages: those around one further up. */
data class Around(
    val messageId: String,
    val earlier: UInt = LOOK,
    val later: UInt = LOOK,
    val moreBefore: Boolean = false,
    val moreAfter: Boolean = false,
)

/** How many messages at a time, when looking back through a chat. */
private const val LOOK = 60u

/** How a message goes out, when there's more to it than sending. */
data class SendWay(
    /** Nobody's device makes a sound for it. */
    val silent: Boolean = false,
    /** Not now but at this time. */
    val atMs: Long? = null,
    /** A reply in a thread that shows in the chat too. */
    val alsoInChat: Boolean = false,
)

data class UiState(
    val phase: Phase = Phase.Starting,
    val account: AccountInfo? = null,
    val conversations: List<ConversationSummary> = emptyList(),
    val openConversationId: String? = null,
    val settingsOpen: Boolean = false,
    val messages: List<MessageView> = emptyList(),
    /** What's in the open chat was read. Until then, an empty list says nothing. */
    val messagesRead: Boolean = false,
    /** The open thread in the open chat: the id of the message it hangs off. */
    val openThread: String? = null,
    /** That message, then the replies, oldest first. */
    val threadMessages: List<MessageView> = emptyList(),
    /** The messages of the open chat that wait for their time, the next one first. */
    val waiting: List<LaterMessage> = emptyList(),
    /** The open chat is to go to its end, where those are. */
    val endWanted: Boolean = false,
    /** To be brought into view; null once it is. */
    val focus: Focus? = null,
    /** Set while [messages] aren't the latest ones. */
    val around: Around? = null,
    val online: Boolean = true,
    /** What the server says of this app's version, and the newest there is. */
    val update: AppUpdate = AppUpdate.NONE,
    val latestVersion: Int = 0,
    /** The version whose card was closed. */
    val closedUpdate: Int = 0,
    val busy: Boolean = false,
    val error: String? = null,
    val serverUrl: String = DEFAULT_SERVER_URL,
    /** Read receipts and typing indicators (kept by the core). */
    val privacy: PrivacySettings = DEFAULT_PRIVACY,
    /** Whether links show what they lead to, on this device (kept by the core). */
    val linkPreviews: Boolean = false,
    /** Who is typing, by conversation id. */
    val typing: Map<String, List<String>> = emptyMap(),
    /** A recovery key that hasn't been confirmed as written down yet. */
    val unconfirmedRecoveryKey: String? = null,
    /** The latest position of everyone sharing their location with us. */
    val sharedLocations: List<SharedLocation> = emptyList(),
    /** The chats we share our own location in. */
    val locationShares: List<LocationShare> = emptyList(),
    val mapOpen: Boolean = false,
    /** The home for the expenses of all chats. */
    val expensesOpen: Boolean = false,
    /** Expenses is one of the tabs. If not, it's on You and under +. */
    val expensesTab: Boolean = false,
    /** A photo or video from the chat list's camera button, waiting for a chat to go to. */
    val waitsForAChat: Boolean = false,
    /** Everyone's avatar and ink we know of, by username (ours too). */
    val profiles: Map<String, PersonProfile> = emptyMap(),
    /** Profile photos on this device, by username. */
    val profilePhotos: Map<String, String> = emptyMap(),
    /** The photos of our groups, by their id: where each is on this phone. */
    val groupPhotos: Map<String, String> = emptyMap(),
    /** A short confirmation at the foot of the screen, gone after 1.7 s. */
    val toast: String? = null,
    /** The server has what calls need: without it, there are no call buttons. */
    val callsOffered: Boolean = false,
    /** It keeps chat backups. */
    val backupsOffered: Boolean = false,
    /** The chat backup, as this device last knew. */
    val backup: BackupStatus? = null,
    /** It has terms and a privacy policy, as pages of its own. */
    val terms: Boolean = false,
    /** The account that takes reports about people, if there is one. */
    val reportsTo: String? = null,
    /** Files on their way down. */
    val fetching: Set<AttachmentRef> = emptySet(),
) {
    fun locationShare(conversationId: String): LocationShare? = locationShares.firstOrNull { it.conversationId == conversationId }

    /** Those of them that are a [message]'s: none for most, whatever else is on its way. */
    fun fetchingFor(message: MessageView): Set<AttachmentRef> = if (message.attachments.isEmpty()) emptySet() else fetching

    /** A message on screen, in the open chat or thread. */
    fun message(id: String): MessageView? = messages.firstOrNull { it.id == id } ?: threadMessages.firstOrNull { it.id == id }

    val openConversation: ConversationSummary?
        get() = conversations.firstOrNull { it.id == openConversationId }

    val showsUpdateCard: Boolean get() = update == AppUpdate.AVAILABLE && closedUpdate < latestVersion

    /** Someone else takes reports about people. */
    val canReport: Boolean get() = reportsTo != null && reportsTo != account?.username

    /** Our avatar and ink, as others see them. */
    val myProfile: PersonProfile?
        get() = account?.let { profiles[it.username] }
}

/** A file in a message, for fetching it and showing that it's on its way. */
data class AttachmentRef(val conversationId: String, val messageId: String, val position: UInt)

/** The message the Rust core wrote for an error, fit to show to people. */
val Throwable.userMessage: String
    get() = message ?: toString()

/**
 * App state for the screens. The Rust core owns the real state (keys, groups,
 * messages); this mirrors what's on screen and runs the sync loop.
 */
class AppViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("messenger", Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(
        // Whether there are call buttons is known before the server says so again.
        UiState(serverUrl = prefs.getString(KEY_SERVER, null) ?: DEFAULT_SERVER_URL, callsOffered = prefs.getBoolean(KEY_CALLS, false),
            expensesTab = prefs.getBoolean(KEY_EXPENSES_TAB, false)),
    )
    val state: StateFlow<UiState> = _state.asStateFlow()

    /** App lock and screen privacy; kept here so they outlive screen rotation. */
    val lock = AppLock(app)

    /** Ink and paper, on this device. */
    val appearance = Appearance(app)

    private var client: MessengerClient? = null
    private var syncJob: Job? = null

    /** The activity is on screen. With the lock, decides whether messages count as read. */
    private var foreground = false

    /** Where to go once the app is ready (a notification was tapped while starting). */
    private var pendingOpen: Destination? = null

    /** What to show in a locked chat, once it's unlocked. */
    private var afterUnlock: Destination? = null

    /** Typing updates go out one at a time, in order. */
    private val typingUpdates = MutableSharedFlow<Pair<String, Boolean>>(
        extraBufferCapacity = 32,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )

    /**
     * Long-polls run here, so they never hold a thread other calls need. More
     * than one, as one from before the phone changed networks can hang on.
     */
    private val pollDispatcher = Executors.newCachedThreadPool().asCoroutineDispatcher()

    private val readingChats = Rereading(viewModelScope) { readConversations() }
    private val readingThread = Rereading(viewModelScope) { readThread() }
    private val showing = Rereading(viewModelScope) { showNews() }
    private val readingMessages = mutableMapOf<String, Rereading>()

    /** Files picked for the next message, by chat, or by "chat/thread" for a thread. */
    private val trays = mutableMapOf<String, AttachmentTray>()

    /** The tray one of the phone's own pickers was opened for. */
    private var pickingFor: String? = null
    private var waiting: Waiting? = null

    /** From the camera on the chats: something just taken, or picked. */
    private class Waiting(val taken: File? = null, val video: Boolean = false, val picked: List<Uri> = emptyList())

    /** Files waiting for one of the few fetches that run at once. */
    private val fetchQueue = ArrayDeque<AttachmentRef>()
    private var fetchesRunning = 0

    /** Where those are that came since the app opened, for a page with messages of its own. */
    val fetched = mutableStateMapOf<AttachmentRef, String>()

    /** Uploads go one round at a time; asking during one asks for another. */
    private var uploading = false
    private var uploadAgain = false

    private fun startCore() {
        viewModelScope.launch {
            try {
                open(_state.value.serverUrl)
                loadAccount()
            } catch (e: Exception) {
                _state.update { it.copy(phase = Phase.Failed(e.userMessage)) }
            }
        }
    }

    /** The splash's "Try again" after the core failed to open. */
    fun retryStart() {
        if (_state.value.phase !is Phase.Failed) return
        _state.update { it.copy(phase = Phase.Starting) }
        startCore()
    }

    /** From the latest sync: our messages whose files haven't gone up yet. */
    private var unsentMedia = 0u

    init {
        // Nothing is on its way to the core yet, and links for other apps can go.
        MediaFiles.removeTemporaryFiles(app)
        startCore()
        viewModelScope.launch {
            typingUpdates.collect { (conversationId, typing) ->
                runCatching { core { it.setTyping(conversationId, typing) } }
            }
        }
        // What went wrong with a call, once its own screen is gone.
        viewModelScope.launch { Calls.problems.collect { showToast(it) } }
        // Messages that were on their way have arrived.
        viewModelScope.launch {
            Sending.sent.collect {
                if (_state.value.phase != Phase.Ready) return@collect
                if (_state.value.openThread != null) readingThread()
                _state.value.openConversationId?.let { readMessages(it) }
                refreshConversations()
            }
        }
        viewModelScope.launch { Network.changes.collect(::networkChanged) }
        // A call's page has the name at once.
        Calls.nameOfChat = { id -> _state.value.conversations.firstOrNull { it.id == id }?.let { it to _state.value.profiles } }
        // Unlocking shows the open chat again, which reads it.
        viewModelScope.launch {
            lock.state.map { it.locked }.distinctUntilChanged().collect { locked ->
                if (!locked) markOpenConversationRead()
            }
        }
    }

    override fun onCleared() {
        // The client stays open: the location sharing service may still use it.
        syncJob?.cancel()
        Calls.setAppSyncing(false)
        Calls.nameOfChat = null
        pollDispatcher.close()
        trays.values.forEach { it.clear() }
    }

    // ---- account ----

    private suspend fun open(serverUrl: String) {
        client = MessengerCore.open(getApplication<Application>(), serverUrl)
    }

    private fun requireClient(): MessengerClient =
        client ?: throw MessengerException.Internal("The app is still starting.")

    private suspend fun <T> core(block: (MessengerClient) -> T): T {
        val c = requireClient()
        return withContext(Dispatchers.IO) { block(c) }
    }

    /** Runs [work] to the end even if the screen that asked for it goes away. */
    private suspend fun <T> detached(work: suspend () -> T): T = viewModelScope.async { work() }.await()

    private suspend fun loadAccount() {
        val account = core { it.account() }
        val pendingKey = core { it.pendingRecoveryKey() }
        _state.update { it.copy(account = account) }
        when {
            account == null -> _state.update { it.copy(phase = Phase.Onboarding) }
            pendingKey != null -> _state.update { it.copy(phase = Phase.RecoveryKey(pendingKey), serverUrl = account.serverUrl) }
            else -> {
                _state.update { it.copy(serverUrl = account.serverUrl) }
                enterApp()
            }
        }
    }

    private fun enterApp() {
        _state.update { it.copy(phase = Phase.Ready) }
        viewModelScope.launch {
            refreshProfiles()
            refreshConversations()
            pendingOpen?.let { to ->
                pendingOpen = null
                viewModelScope.launch { show(to) }
            }
            refreshLocations()
            loadSettings()
            noteTimeZone()
            // Our photo goes up again before it could expire on the server.
            runCatching { core { it.refreshProfilePhoto() } }
        }
        recallUpdate()
        startSync()
        // Files that didn't finish going up last time.
        sendPendingMedia()
    }

    private suspend fun loadSettings() {
        runCatching { core { it.privacySettings() } }.onSuccess { privacy -> _state.update { it.copy(privacy = privacy) } }
        runCatching { core { it.linkPreviews() } }.onSuccess { on -> _state.update { it.copy(linkPreviews = on) } }
        runCatching { core { it.pendingRecoveryKey() } }.onSuccess { key -> _state.update { it.copy(unconfirmedRecoveryKey = key) } }
        askServer()
    }

    private var serverAsked = false
    private var asking: Job? = null

    /** This app's own version code. */
    private val version: UInt by lazy {
        val app = getApplication<Application>()
        PackageInfoCompat.getLongVersionCode(app.packageManager.getPackageInfo(app.packageName, 0)).toUInt()
    }

    /** What was last heard of the versions, until the server says. */
    private fun recallUpdate() {
        val oldest = prefs.getInt(KEY_OLDEST, 0).takeIf { it > 0 }?.toUInt()
        _state.update { it.copy(update = updateFor(AppVersions(latest = null, oldest = oldest), version), closedUpdate = prefs.getInt(KEY_CLOSED_UPDATE, 0)) }
    }

    fun closeUpdateCard() {
        prefs.edit().putInt(KEY_CLOSED_UPDATE, _state.value.latestVersion).apply()
        _state.update { it.copy(closedUpdate = it.latestVersion) }
    }

    /**
     * What the server offers. Asked again after a sync until it has said so:
     * the app may have started offline. And each time the app comes back:
     * there may be a new version.
     */
    private suspend fun askServer() {
        if (serverAsked) return
        val one = asking?.takeIf { it.isActive } ?: viewModelScope.launch { readServer() }.also { asking = it }
        one.join()
    }

    private suspend fun readServer() {
        runCatching { core { it.serverInfo() } }.onSuccess { info ->
            serverAsked = true
            // An app that's too old stays so, also when it starts offline.
            prefs.edit().putInt(KEY_OLDEST, info.android.oldest?.toInt() ?: 0).apply()
            _state.update { it.copy(update = updateFor(info.android, version), latestVersion = info.android.latest?.toInt() ?: 0) }
            prefs.edit().putBoolean(KEY_CALLS, info.calls).apply()
            _state.update { it.copy(callsOffered = info.calls, backupsOffered = info.backups, terms = info.terms, reportsTo = info.reportsTo) }
        }
    }

    fun setServerUrl(url: String) = _state.update { it.copy(serverUrl = url) }

    private fun normalizedServerUrl(): String {
        val url = _state.value.serverUrl.trim().trimEnd('/')
        if (!url.startsWith("http://") && !url.startsWith("https://")) {
            throw MessengerException.InvalidInput("The server address should look like https://chat.example.com")
        }
        prefs.edit().putString(KEY_SERVER, url).apply()
        _state.update { it.copy(serverUrl = url) }
        return url
    }

    /** Signs up; [invite] is the code a server that lets people in by invitation asks for. */
    fun register(username: String, invite: String? = null) = whileBusy {
        open(normalizedServerUrl())
        val registration = core { it.register(username, invite) }
        _state.update { it.copy(account = registration.account, phase = Phase.RecoveryKey(registration.recoveryKey)) }
    }

    fun recover(username: String, recoveryKey: String) = whileBusy {
        open(normalizedServerUrl())
        val account = core { it.recover(username, recoveryKey) }
        _state.update { it.copy(account = account) }
        enterApp()
    }

    fun confirmRecoveryKeySaved() = whileBusy {
        core { it.confirmRecoveryKeySaved() }
        _state.update { it.copy(unconfirmedRecoveryKey = null) }
        if (_state.value.phase != Phase.Ready) enterApp()
    }

    // ---- linked devices ----

    /** This device's name, as other devices list it. */
    private fun deviceName(): String {
        val app = getApplication<Application>()
        val named = runCatching {
            android.provider.Settings.Global.getString(app.contentResolver, android.provider.Settings.Global.DEVICE_NAME)
        }.getOrNull()
        return named?.takeIf { it.isNotBlank() } ?: android.os.Build.MODEL
    }

    /** On a new device: the text for the QR code another device scans. */
    suspend fun beginLink(): String {
        open(normalizedServerUrl())
        val name = deviceName()
        return core { it.beginLink(name) }
    }

    /** On the new device: waits until the other device approves, then signs in. */
    suspend fun waitForLink() {
        while (true) {
            val done = try {
                core { it.finishLink() }
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
                return
            }
            if (done) {
                loadAccount()
                return
            }
            kotlinx.coroutines.delay(2_000)
        }
    }

    /** The name a device showing [code] gave itself. Throws if it isn't a link code. */
    suspend fun linkRequestName(code: String): String = core { it.linkRequestName(code) }

    suspend fun approveLink(code: String, withHistory: Boolean) = detached {
        core { it.approveLink(code, withHistory) }
        syncNow()
    }

    suspend fun linkedDevices(): List<LinkedDevice> = core { it.devices() }

    suspend fun removeDevice(deviceId: String) = detached { core { it.removeDevice(deviceId) } }

    // ---- Claude on a computer ----

    suspend fun connectors(): List<Connector> = core { it.connectors() }

    /** The chats that can be picked for it. */
    suspend fun chatsForConnector(): List<ConversationSummary> = core { it.chatsForConnector() }

    /** What the computer showing [code] is called. Throws if the code is no longer good. */
    suspend fun connectorName(code: String): String = core { it.connectorRequest(code).name }

    suspend fun approveConnector(code: String, choice: ConnectorChoice) = detached {
        core { it.approveConnector(code, choice.chats.toList(), choice.maySend, choice.withEarlier) }
        syncNow()
    }

    suspend fun setConnector(id: String, choice: ConnectorChoice) = detached {
        core { it.setConnector(id, choice.chats.toList(), choice.maySend, choice.withEarlier) }
        syncNow()
    }

    suspend fun removeConnector(id: String) = detached {
        core { it.removeConnector(id) }
        syncNow()
    }

    /** A new account key with the recovery key: every other device is signed out, and chats end until started again. */
    suspend fun resetIdentity(recoveryKey: String) = detached {
        stopSync()
        try {
            val account = core { it.resetIdentity(recoveryKey) }
            _state.update { it.copy(account = account) }
            refreshConversations()
        } finally {
            startSync()
        }
    }

    // ---- account settings (these throw so the settings screen can show errors inline) ----

    /** Replaces the recovery key. The old one stops working at once. */
    /** A new invite code for someone to sign up with: it works once, for a week. */
    suspend fun createInvite(): Invite = detached { core { it.createInvite() } }

    /** Whether this account's server asks new people for an invite code. */
    suspend fun serverInviteOnly(): Boolean = core { it.serverInfo() }.inviteOnly

    suspend fun newRecoveryKey(): String = detached {
        val key = core { it.newRecoveryKey() }
        _state.update { it.copy(unconfirmedRecoveryKey = key) }
        key
    }

    // ---- the chat backup ----

    /** What there is to say about the backup, for the settings. */
    suspend fun refreshBackup() {
        val status = runCatching { core { it.backupStatus() } }.getOrNull() ?: return
        _state.update { it.copy(backup = status) }
    }

    /** Whether the server keeps backups, before the first sync says so. */
    fun askAboutBackups() {
        viewModelScope.launch { askServer() }
    }

    /** At sign-up, when nothing has to be typed. It's in Settings if this doesn't work. */
    fun startBackups() {
        viewModelScope.launch { runCatching { turnOnBackup(null) } }
    }

    /** Needs the recovery key if this phone doesn't have what comes from it. */
    suspend fun turnOnBackup(recoveryKey: String?) = changeBackup { it.turnOnBackup(recoveryKey) }

    /** Also deletes the backup on the server. */
    suspend fun turnOffBackup() = changeBackup { it.turnOffBackup() }

    /** Makes one now, or tries again to bring the chats back. */
    suspend fun backUpNow() = changeBackup { it.backUpNow() }

    private suspend fun changeBackup(change: (MessengerClient) -> Unit) = detached {
        try {
            core(change)
        } finally {
            refreshBackup()
        }
        // Chats may have come from the backup.
        refreshConversations()
    }

    /** Leaves every chat, deletes the account on the server and erases this device. */
    suspend fun deleteAccount() = removeAccount { it.deleteAccount() }

    /** Leaves every chat and erases this device; the recovery key brings the account back. */
    suspend fun removeFromDevice() = removeAccount { it.removeFromDevice() }

    private suspend fun removeAccount(action: (MessengerClient) -> Unit) = detached {
        Calls.leave()
        stopSync()
        try {
            core(action)
        } catch (e: Exception) {
            startSync()
            throw e
        }
        LocationSharingService.stop(getApplication<Application>())
        forgetLocalState()
        lock.reset()
        _state.update { UiState(phase = Phase.Onboarding, serverUrl = it.serverUrl) }
    }

    /** The account is leaving this device: no more pushes or notifications, and the look and tips back to the start. */
    private fun forgetLocalState() {
        // Whoever signs in next asks for themselves, perhaps another server.
        asking?.cancel()
        serverAsked = false
        Calls.forget()
        Push.forget(getApplication<Application>())
        Reminders.forget(getApplication<Application>())
        Notifier.cancelAll(getApplication<Application>())
        VoicePlayer.stop()
        trays.values.forEach { it.clear() }
        trays.clear()
        fetchQueue.clear()
        fetched.clear()
        photosToFetch.clear()
        MediaFiles.removeTemporaryFiles(getApplication<Application>())
        EmojiCatalog.reset(getApplication<Application>())
        appearance.reset()
        prefs.edit().remove(KEY_EXPENSES_TAB).apply()
        tips.edit().clear().apply()
        dismissedTips = emptySet()
    }

    /**
     * Panic wipe: erases this device at once, without the network. The
     * recovery key brings the account back, without the old messages.
     */
    fun wipeThisDevice() {
        if (_state.value.phase != Phase.Ready) return
        stopSync()
        LocationSharingService.stop(getApplication<Application>())
        forgetLocalState()
        // Off the screen first; the files go a moment later.
        val serverUrl = _state.value.serverUrl
        _state.value = UiState(phase = Phase.Onboarding, serverUrl = serverUrl)
        lock.reset()
        viewModelScope.launch {
            try {
                detached { core { it.wipeThisDevice() } }
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
        }
    }

    fun setPrivacy(settings: PrivacySettings) {
        val previous = _state.value.privacy
        _state.update { it.copy(privacy = settings, typing = if (settings.typingIndicators) it.typing else emptyMap()) }
        viewModelScope.launch {
            try {
                core { it.setPrivacySettings(settings) }
            } catch (e: Exception) {
                _state.update { it.copy(privacy = previous, error = e.userMessage) }
            }
        }
    }

    fun setLinkPreviews(on: Boolean) {
        _state.update { it.copy(linkPreviews = on) }
        viewModelScope.launch {
            try {
                core { it.setLinkPreviews(on) }
            } catch (e: Exception) {
                _state.update { it.copy(linkPreviews = !on, error = e.userMessage) }
            }
            // The links on screen gain what they lead to, or lose it.
            _state.value.openConversationId?.let { loadMessages(it) }
            if (_state.value.openThread != null) loadThread()
        }
    }

    /**
     * Reads the page behind a link that's being written. The site sees this
     * device, so only with previews on.
     */
    suspend fun readLink(url: String): LinkDraft? {
        if (!_state.value.linkPreviews) return null
        return runCatching { core { it.readLink(url) } }.getOrNull()
    }

    /** Messages whose missing preview was looked for since the app started. */
    private val previewsSought = mutableSetOf<String>()
    private val seekingPreview = Mutex()

    /**
     * Gets the preview of a message that came without one: whoever wrote it
     * has them off. Only for well-known sites (the core sees to that), as
     * another could be the sender's own and tell them when it's read.
     */
    fun fillPreview(conversationId: String, message: MessageView) {
        val preview = message.preview ?: return
        if (!_state.value.linkPreviews || preview.fromPage || preview.site == LinkSite.WEB || message.vanish) return
        if (!previewsSought.add(message.id)) return
        viewModelScope.launch {
            // One after the other: a chat can be full of links.
            seekingPreview.withLock {
                val draft = runCatching { core { it.readLinkOf(conversationId, message.id) } }.getOrNull() ?: return@launch
                val picture = draft.picture?.let { bytes ->
                    withContext(Dispatchers.Default) { Preparation.linkPicture(bytes, withoutBars = draft.preview.site == LinkSite.YOU_TUBE)?.first }
                }
                val found = NewPreview(draft.preview.url, draft.preview.title, draft.preview.description, picture)
                runCatching { core { it.keepPreview(conversationId, message.id, found) } }.getOrElse { return@launch }
            }
            if (_state.value.openConversationId == conversationId) loadMessages(conversationId)
            if (_state.value.openThread != null) loadThread()
        }
    }

    /** The picture that came with a message's link. */
    suspend fun previewPicture(conversationId: String, messageId: String): ByteArray? =
        runCatching { core { it.previewPicture(conversationId, messageId) } }.getOrNull()

    // ---- sync ----

    /**
     * A request got no answer: another try, a little later, decides whether
     * there's no connection.
     */
    private var doubt: Job? = null

    private fun gotThrough() {
        doubt?.cancel()
        doubt = null
        _state.update { it.copy(online = true) }
    }

    /** What fails while the app isn't on screen says nothing: Android cuts it off from the network then. */
    private fun gotNoAnswer() {
        if (!foreground || !_state.value.online || doubt != null) return
        doubt = viewModelScope.launch {
            delay(if (Network.isConnected) 6_000L else 2_000L)
            val c = client
            if (_state.value.phase != Phase.Ready || c == null) {
                doubt = null
                return@launch
            }
            val report = try {
                syncOnce(c, 0u)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                doubt = null
                if (e is MessengerException.Network) {
                    _state.update { it.copy(online = false) }
                    // The round that's going may hang; one that doesn't wait
                    // says sooner that we're back.
                    restartSync()
                }
                return@launch
            }
            // This job ends with the doubt; what came has to be shown.
            viewModelScope.launch { apply(report) }
            gotThrough()
        }
    }

    private fun restartSync() {
        if (syncJob == null) return
        syncJob?.cancel()
        syncJob = null
        startSync()
    }

    /**
     * The app is on screen again. Connections from before it left are likely
     * dead, and the loop may be in one, or in a long pause.
     */
    private fun cameBack() {
        if (_state.value.phase != Phase.Ready) return
        client?.networkChanged()
        if (Network.isConnected) _state.update { it.copy(online = true) }
        serverAsked = false
        restartSync()
        // Now, not once the round has waited for messages.
        viewModelScope.launch { askServer() }
    }

    private fun startSync() {
        if (syncJob != null) return
        val c = client ?: return
        Calls.setAppSyncing(true)
        syncJob = viewModelScope.launch {
            var failures = 0
            Calls.prepare(getApplication<Application>())
            // What waited while the app was closed, or had no connection.
            Sending.now()
            while (isActive) {
                // After trouble one that doesn't wait: it says we're back.
                val wait = if (failures == 0 && _state.value.online) 25_000u else 0u
                try {
                    val report = syncOnce(c, wait)
                    gotThrough()
                    failures = 0
                    // The next round doesn't wait for the screen: it's what
                    // gets ready for a call that rings.
                    viewModelScope.launch {
                        apply(report)
                        askServer()
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (e !is MessengerException.Network) {
                        _state.update { it.copy(error = e.userMessage) }
                    } else {
                        gotNoAnswer()
                    }
                    // Someone who's looking shouldn't wait long to be back.
                    val longest = if (foreground) 8_000L else 30_000L
                    delay(if (failures == 0) 300L else (500L shl failures.coerceAtMost(6)).coerceAtMost(longest))
                    failures++
                }
            }
        }
    }

    /**
     * One round. What it brought, such as a call, no other says again: so it's
     * shown even if another round took over meanwhile.
     */
    private suspend fun syncOnce(c: MessengerClient, waitMs: UInt): SyncReport {
        val round = viewModelScope.async(pollDispatcher) { runCatching { c.sync(waitMs) } }
        try {
            return round.await().getOrThrow()
        } catch (e: CancellationException) {
            viewModelScope.launch { round.await().onSuccess { if (_state.value.phase == Phase.Ready) apply(it) } }
            throw e
        }
    }

    /**
     * The connection went, came back or is another one. What's still open over
     * the last one would only time out.
     */
    private fun networkChanged(online: Boolean) {
        if (_state.value.phase != Phase.Ready) return
        doubt?.cancel()
        doubt = null
        if (!online) {
            // Often only for a moment, as when the phone wakes.
            gotNoAnswer()
            return
        }
        syncJob?.cancel()
        syncJob = null
        startSync()
    }

    private fun stopSync() {
        syncJob?.cancel()
        syncJob = null
        Calls.setAppSyncing(false)
    }

    /** One round now, without waiting (pull to refresh, back from background). */
    fun syncNow() {
        if (_state.value.phase != Phase.Ready) return
        viewModelScope.launch {
            try {
                Calls.prepare(getApplication<Application>())
                val report = core { it.sync(0u) }
                gotThrough()
                apply(report)
            } catch (e: Exception) {
                if (e is MessengerException.Network) gotNoAnswer()
            }
        }
    }

    /** What syncs brought that isn't on screen yet. */
    private var news = News()

    private class News {
        val typing = mutableSetOf<String>()
        val chats = mutableSetOf<String>()
        var profiles = false
        var messages = false
        var files = false
    }

    /** Shows what a sync brought. If that takes longer than the next one, both go on screen together. */
    private suspend fun apply(report: SyncReport) {
        // A sync only takes in.
        Sending.now()
        Calls.changed(report.callsChanged)
        if (_state.value.phase != Phase.Ready) return
        unsentMedia = report.unsentMedia
        news.typing += report.typingChanged
        news.chats += report.updatedConversations
        if (report.profilesChanged) news.profiles = true
        if (report.newMessages > 0u) news.messages = true
        if (report.unsentMedia > 0u || report.backupDue) news.files = true
        showing()
    }

    private suspend fun showNews() {
        val new = news
        news = News()
        if (new.profiles || photosMissing) refreshProfiles()
        // First what someone is looking at.
        if (_state.value.openThread != null) loadThread()
        _state.value.openConversationId?.let { loadMessages(it) }
        new.typing.forEach { refreshTyping(it) }
        refreshConversations()
        // Cheap, and it also notices shares that just ran out.
        refreshLocations()
        showNotifications()
        clearReadNotifications()
        refreshReminders()
        if (new.files) sendPendingMedia()
        if (new.messages) viewModelScope.launch { fetchNewMedia(new.chats.filter { it != _state.value.openConversationId }) }
    }

    /**
     * New messages as notifications, unless they're on screen already: the
     * open chat shows its own, and the chat list shows them all.
     */
    private suspend fun showNotifications() {
        val notes = runCatching { core { it.takeNotifications(50u) } }.getOrNull()
        if (notes.isNullOrEmpty()) return
        val app = getApplication<Application>()
        val state = _state.value
        when {
            !foreground || lock.state.value.locked || state.mapOpen || (state.expensesOpen && state.openConversationId == null) -> Notifier.show(app, notes)
            // A reply in a thread that isn't open still gets one.
            state.openConversationId != null -> Notifier.show(app, notes) { note ->
                note.conversationId == state.openConversationId && (note.threadRoot == null || note.threadRoot == state.openThread)
            }
            state.settingsOpen -> Notifier.show(app, notes)
            else -> Unit
        }
    }

    /** What's due at a time of its own, and when the phone is to wake up for the next. */
    private suspend fun refreshReminders() {
        client?.let { Reminders.refresh(getApplication<Application>(), it) }
    }

    /** Takes down the notifications of messages read on another device, or deleted. */
    private suspend fun clearReadNotifications() {
        val app = getApplication<Application>()
        runCatching { core { client -> Notifier.clearRead(app) { client.stillUnread(it) } } }
    }

    private val fetchingPhotos = mutableSetOf<String>()

    /**
     * Fetches the photos of the groups that have one (the core keeps them),
     * and forgets those that aren't any group's now.
     */
    private fun fetchGroupPhotos(chats: List<ConversationSummary>) {
        val wanted = chats.mapNotNull { chat -> (chat.picture as? GroupPicture.Photo)?.let { it.id to chat.id } }.toMap()
        if (_state.value.groupPhotos.keys.any { it !in wanted }) _state.update { it.copy(groupPhotos = it.groupPhotos.filterKeys(wanted::containsKey)) }
        for ((id, chat) in wanted) {
            if (id in _state.value.groupPhotos || !fetchingPhotos.add(id)) continue
            viewModelScope.launch {
                val path = runCatching { core { it.groupPhoto(chat) } }.getOrNull()
                if (path != null) {
                    ProfilePhotoCache.prepare(listOf(path))
                    _state.update { it.copy(groupPhotos = it.groupPhotos + (id to path)) }
                } else {
                    // Offline, most likely. Not again at once.
                    delay(30_000)
                }
                fetchingPhotos.remove(id)
            }
        }
    }

    private suspend fun refreshConversations() = readingChats()

    private suspend fun readConversations() {
        val before = _state.value.conversations
        runCatching { core { it.conversations().keeping(before, ConversationSummary::id) } }.onSuccess { list ->
            _state.update { it.copy(conversations = list) }
            _moneyTurns.value++
            fetchGroupPhotos(list)
        }
        // A chat open on screen that was merged into another with the same
        // person (both started one at once) carries on in that one.
        val open = _state.value.openConversationId ?: return
        if (_state.value.conversations.none { it.id == open }) {
            val current = runCatching { core { it.currentConversationId(open) } }.getOrNull()
            if (current != null && current != open && _state.value.conversations.any { it.id == current }) {
                openConversation(current)
            }
        }
    }

    private suspend fun loadMessages(conversationId: String) {
        readMessages(conversationId)
        if (canMarkRead) mark { it.markRead(conversationId) }
    }

    private suspend fun readMessages(conversationId: String) = readingMessages.getOrPut(conversationId) {
        Rereading(viewModelScope) {
            try {
                val asked = _state.value.around
                val (list, around) = readPage(conversationId)
                // After the page: one that goes out in between is in neither
                // of them for a moment, instead of in both.
                val waiting = laterMessages(conversationId)
                val before = _state.value
                val kept = withContext(Dispatchers.Default) {
                    list.keeping(before.messages, MessageView::id, MessageView::isAs) to waiting?.keeping(before.waiting, LaterMessage::id)
                }
                _state.update {
                    // Not if we've gone elsewhere in it meanwhile: that's read next.
                    if (it.openConversationId == conversationId && it.around === asked) {
                        it.copy(messages = kept.first, messagesRead = true, around = around, waiting = kept.second ?: it.waiting)
                    } else it
                }
                fetchAutomatically(conversationId, list)
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
        }
    }()

    /** A chat's latest messages, or those around the one that's looked for or at. */
    private suspend fun readPage(conversationId: String): Pair<List<MessageView>, Around?> {
        suspend fun read(around: Around): Pair<List<MessageView>, Around>? =
            runCatching { core { it.messagesAround(conversationId, around.messageId, around.earlier, around.later) } }.getOrNull()
                ?.let { it.messages to around.copy(moreBefore = it.moreBefore, moreAfter = it.moreAfter) }

        val state = _state.value.takeIf { it.openConversationId == conversationId }
        state?.around?.let { around -> read(around)?.let { return it } }
        val latest = core { it.messages(conversationId, 500u) }
        val focus = state?.focus?.takeIf { state.openThread == null }
        if (focus == null || latest.any { it.id == focus.messageId }) return latest to null
        return read(Around(focus.messageId)) ?: (latest to null).also { notHere(focus) }
    }

    private fun notHere(focus: Focus) {
        showToast("That message isn’t here any more")
        focused(focus)
    }

    /** The message is in view, or there's none to show. */
    fun focused(focus: Focus) = _state.update { if (it.focus === focus) it.copy(focus = null) else it }

    private var looking: Job? = null

    /** More of the open chat, [before] what's there of it or after. */
    fun lookFurther(before: Boolean) {
        val id = _state.value.openConversationId ?: return
        val around = _state.value.around ?: return
        if (looking?.isActive == true || !(if (before) around.moreBefore else around.moreAfter)) return
        _state.update { it.copy(around = if (before) around.copy(earlier = around.earlier + LOOK) else around.copy(later = around.later + LOOK)) }
        looking = viewModelScope.launch { readMessages(id) }
    }

    /** Back to the end of the open chat, from further up. */
    fun showLatest() {
        val id = _state.value.openConversationId ?: return
        if (!leaveLookingBack()) return
        viewModelScope.launch { readMessages(id) }
    }

    /** What's read next are the latest messages. Whether they weren't already. */
    private fun leaveLookingBack(): Boolean {
        if (_state.value.around == null) return false
        _state.update { it.copy(around = null, focus = null) }
        return true
    }

    private suspend fun loadThread() {
        val conversationId = _state.value.openConversationId ?: return
        val root = _state.value.openThread ?: return
        readingThread()
        if (canMarkRead) mark { it.markThreadRead(conversationId, root) }
    }

    private suspend fun readThread() {
        val conversationId = _state.value.openConversationId ?: return
        val root = _state.value.openThread ?: return
        try {
            val before = _state.value.threadMessages
            val list = core { it.threadMessages(conversationId, root, 500u).keeping(before, MessageView::id, MessageView::isAs) }
            if (_state.value.openThread == root) {
                _state.update { it.copy(threadMessages = list) }
                _state.value.focus?.let { focus -> if (list.none { it.id == focus.messageId }) notHere(focus) }
            }
            fetchAutomatically(conversationId, list)
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
        }
    }

    /** That we've read something; the others may get to know. */
    private suspend fun mark(read: (MessengerClient) -> Unit) {
        runCatching { core(read) }.onFailure { e -> _state.update { it.copy(error = e.userMessage) } }
        Sending.now()
    }

    /** Messages only count as read (and send read receipts) while someone can see them. */
    private val canMarkRead: Boolean
        get() = foreground && !lock.state.value.locked

    fun setForeground(value: Boolean) {
        val was = foreground
        foreground = value
        if (value && !was) cameBack()
        if (!value) {
            doubt?.cancel()
            doubt = null
        }
        AppVisibility.onScreen.value = value
        if (value) {
            markOpenConversationRead()
            noteTimeZone()
            if (_state.value.locationShares.isNotEmpty()) LocationSharingService.start(getApplication<Application>())
        } else if (uploading || unsentMedia > 0u || Sending.isBusy) {
            // Android may stop the app before they're gone.
            MediaUploadWorker.enqueue(getApplication<Application>())
        }
    }

    private fun markOpenConversationRead() {
        val id = _state.value.openConversationId ?: return
        if (!canMarkRead || _state.value.phase != Phase.Ready) return
        Notifier.cancel(getApplication<Application>(), id)
        val thread = _state.value.openThread
        viewModelScope.launch {
            runCatching { core { it.markRead(id) } }
            if (thread != null) runCatching { core { it.markThreadRead(id, thread) } }
            Sending.now()
            refreshConversations()
        }
    }

    // ---- location sharing ----

    suspend fun refreshLocations() {
        val shared = runCatching { core { it.sharedLocations() } }.getOrNull()
        val shares = runCatching { core { it.locationShares() } }.getOrNull()
        val hadShares = _state.value.locationShares.isNotEmpty()
        _state.update {
            it.copy(sharedLocations = shared ?: it.sharedLocations, locationShares = shares ?: it.locationShares)
        }
        if (shares != null) {
            // The service also stops by itself once nothing is shared.
            if (shares.isEmpty() && hadShares) LocationSharingService.stop(getApplication<Application>())
            if (shares.isNotEmpty() && !hadShares && foreground) LocationSharingService.start(getApplication<Application>())
        }
    }

    /** Starts sharing our location in a chat until [untilMs] (null: until we stop). */
    suspend fun startSharingLocation(conversationId: String, untilMs: Long?) = detached {
        core { it.startSharingLocation(conversationId, untilMs) }
        Sending.now()
        refreshLocations()
        LocationSharingService.start(getApplication<Application>())
    }

    suspend fun stopSharingLocation(conversationId: String) = detached {
        core { it.stopSharingLocation(conversationId) }
        Sending.now()
        refreshLocations()
    }

    fun openMap() {
        _state.update { it.copy(mapOpen = true) }
        viewModelScope.launch { refreshLocations() }
    }

    fun openExpenses() = _state.update { it.copy(expensesOpen = true) }

    fun setExpensesTab(on: Boolean) {
        prefs.edit().putBoolean(KEY_EXPENSES_TAB, on).apply()
        _state.update { it.copy(expensesTab = on) }
    }

    fun closeExpenses() = _state.update { it.copy(expensesOpen = false) }

    fun closeMap() = _state.update { it.copy(mapOpen = false) }

    // ---- profile ----

    private suspend fun refreshProfiles() {
        val list = runCatching { core { it.profiles() } }.getOrNull() ?: return
        photosMissing = false
        val withPhoto = list.filter { it.hasPhoto }
        _state.update { now ->
            now.copy(
                profiles = list.associateBy { it.username },
                // Whoever has a new one keeps the last until it's here.
                profilePhotos = withPhoto.mapNotNull { p -> (p.photoPath ?: now.profilePhotos[p.username])?.let { p.username to it } }.toMap(),
            )
        }
        // Most of those there are in a chat: not all of them, each takes a megabyte.
        val faces = _state.value.profilePhotos.values.take(40)
        viewModelScope.launch { ProfilePhotoCache.prepare(faces) }
        photosToFetch.clear()
        withPhoto.filter { it.photoPath == null && it.username !in photosComing }.mapTo(photosToFetch) { it.username }
        fetchProfilePhotos()
    }

    /** Whose photo isn't on this device yet, and whose is on its way. */
    private val photosToFetch = ArrayDeque<String>()
    private val photosComing = mutableSetOf<String>()

    /** Some couldn't be had for want of a connection. */
    private var photosMissing = false

    /** Fetches those that aren't here yet, a few at a time. Nothing waits for them. */
    private fun fetchProfilePhotos() {
        while (photosComing.size < 3) {
            val name = photosToFetch.removeFirstOrNull() ?: return
            photosComing += name
            viewModelScope.launch {
                try {
                    val path = core { it.profilePhoto(name) }
                    if (path != null) {
                        ProfilePhotoCache.prepare(listOf(path))
                        _state.update { it.copy(profilePhotos = it.profilePhotos + (name to path)) }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (e is MessengerException.Network) photosMissing = true
                }
                photosComing -= name
                fetchProfilePhotos()
            }
        }
    }

    /** Sets our profile photo from a square JPEG, or removes it (null), and shares it with every chat. */
    fun setProfilePhoto(jpeg: ByteArray?, done: (Boolean) -> Unit = {}) {
        viewModelScope.launch {
            val file = jpeg?.let { bytes ->
                java.io.File(getApplication<Application>().cacheDir, "profile-${java.util.UUID.randomUUID()}.jpg").apply { writeBytes(bytes) }
            }
            try {
                core { it.setProfilePhoto(file?.path) }
                Sending.now()
                refreshProfiles()
                done(true)
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
                done(false)
            } finally {
                file?.delete()
            }
        }
    }

    /** Sets our avatar (null: our initial) and ink, and shares them with every chat. */
    fun setProfile(avatar: AvatarDrawing?, ink: Ink) {
        appearance.changeInk(ink)
        viewModelScope.launch {
            try {
                core { it.setProfile(avatar?.id ?: "", ink.id) }
                Sending.now()
                refreshProfiles()
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
        }
    }

    /** Sets what we say about ourselves. Returns what's wrong with it, if anything is. */
    suspend fun setAbout(name: String, pronouns: String, title: String): String? {
        val problem = runCatching { core { it.setAbout(name, pronouns, title) } }.exceptionOrNull()?.userMessage
        Sending.now()
        refreshProfiles()
        return problem
    }

    /** Sets our status, or clears it (null). Returns what's wrong with it, if anything is. */
    suspend fun setStatus(status: PersonStatus?): String? {
        val problem = runCatching { core { it.setStatus(status) } }.exceptionOrNull()?.userMessage
        Sending.now()
        refreshProfiles()
        return problem
    }

    /** Shows others what time it is for us, or no longer. */
    suspend fun showLocalTime(on: Boolean) {
        runCatching { core { it.shareTimeZone(if (on) java.util.TimeZone.getDefault().id else null) } }
            .onFailure { e -> _state.update { it.copy(error = e.userMessage) } }
        Sending.now()
        refreshProfiles()
    }

    /** Where this phone is now: if we show our time, the others hear when it has moved. */
    private fun noteTimeZone() {
        if (_state.value.phase != Phase.Ready) return
        viewModelScope.launch {
            runCatching { core { it.noteTimeZone(java.util.TimeZone.getDefault().id) } }
            Sending.now()
        }
    }

    // ---- tips ----

    private val tips = app.getSharedPreferences(TIPS, Context.MODE_PRIVATE)

    /** Suggestions on the chat list that were done or dismissed. */
    var dismissedTips by mutableStateOf(tips.getStringSet(KEY_DISMISSED, emptySet()).orEmpty().toSet())
        private set

    fun dismissTip(id: String) {
        dismissedTips = dismissedTips + id
        tips.edit().putStringSet(KEY_DISMISSED, dismissedTips).apply()
    }

    // ---- typing ----

    suspend fun refreshTyping(conversationId: String) {
        val names = runCatching { core { it.typingUsers(conversationId) } }.getOrDefault(emptyList())
        _state.update { state ->
            state.copy(typing = if (names.isEmpty()) state.typing - conversationId else state.typing + (conversationId to names))
        }
    }

    /** Tells the others we're typing (or stopped). The core throttles repeats. */
    fun setTyping(conversationId: String, typing: Boolean) {
        if (!_state.value.privacy.typingIndicators) return
        typingUpdates.tryEmit(conversationId to typing)
    }

    // ---- calls ----

    /** Calls the other person in a chat, or everyone in a group; the microphone is allowed already, and for video maybe the [camera]. */
    fun startCall(conversationId: String, video: Boolean, camera: Boolean) {
        VoicePlayer.stop()
        viewModelScope.launch {
            try {
                Calls.start(conversationId, video, camera)
            } catch (e: MessengerException.Network) {
                _state.update { it.copy(error = "No connection, so the call didn't go through.") }
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
        }
    }

    // ---- navigation ----

    /** [at]: the message to open it at, instead of at its end. */
    fun openConversation(id: String, at: String? = null) {
        trays.keys.filter { it != id && !it.startsWith("$id/") }.forEach(::dropTray)
        _state.update {
            it.copy(
                openConversationId = id, messages = emptyList(), messagesRead = false, waiting = emptyList(), endWanted = false,
                openThread = null, threadMessages = emptyList(), focus = at?.let(::Focus), around = null,
            )
        }
        Notifier.cancel(getApplication<Application>(), id)
        if (_state.value.callsOffered) Calls.warmUp(getApplication<Application>())
        viewModelScope.launch {
            loadMessages(id)
            refreshConversations()
        }
    }

    /** To a message in any chat, or in the open one: it was found, or saved. */
    fun go(to: Destination) {
        viewModelScope.launch { show(to) }
    }

    /** A notification was tapped. */
    fun openFromNotification(to: Destination) {
        if (_state.value.phase != Phase.Ready) {
            pendingOpen = to
            return
        }
        viewModelScope.launch {
            // The push may have brought a chat this screen hasn't seen yet.
            refreshConversations()
            show(to)
        }
    }

    private suspend fun show(to: Destination) {
        val chat = _state.value.conversations.firstOrNull { it.id == to.conversationId } ?: return
        _state.update { it.copy(mapOpen = false, settingsOpen = false, expensesOpen = false) }
        if (chat.locked && (to.waiting || to.message != null) && _state.value.openConversationId != chat.id) {
            // One question at a time: the app's own lock first.
            lock.state.first { !it.locked }
            openChat(chat)
            afterUnlock = to
        } else {
            arrive(to)
        }
    }

    private suspend fun arrive(to: Destination) {
        val id = to.conversationId
        val message = to.message
        // A reminder from a locked chat doesn't say that it's in a thread.
        val thread = to.thread ?: message?.let { savedMessages(id)?.firstOrNull { saved -> saved.message.id == it } }
            ?.message?.takeUnless { it.alsoInChat }?.threadRoot
        val isOpen = _state.value.openConversationId == id
        when {
            to.waiting && isOpen -> {
                if (_state.value.openThread != null) closeThread()
                leaveLookingBack()
                // What's wrong with one of them may be new.
                loadMessages(id)
                _state.update { it.copy(endWanted = it.openConversationId == id) }
            }
            // From within the chat: what's being written there stays.
            isOpen && message != null && thread == null -> {
                // One that's in the chat as it is: nothing to read for it.
                val isHere = _state.value.messages.any { it.id == message }
                _state.update {
                    it.copy(
                        openThread = null, threadMessages = emptyList(),
                        focus = Focus(message), around = it.around.takeIf { isHere },
                    )
                }
                if (!isHere) loadMessages(id)
            }
            else -> {
                if (!isOpen || message == null) openConversation(id, at = message.takeIf { thread == null })
                thread?.let { openThread(it, at = message) }
            }
        }
    }

    /** A locked chat was unlocked: opens it, at what it was unlocked for. */
    fun openUnlocked(id: String) {
        val to = afterUnlock?.takeIf { it.conversationId == id }
        afterUnlock = null
        if (to != null) viewModelScope.launch { arrive(to) } else openConversation(id)
    }

    /** Back to the list of chats, from wherever it is. */
    fun closeToChats() {
        if (_state.value.openConversationId != null) closeConversation()
        _state.update { it.copy(mapOpen = false, settingsOpen = false, expensesOpen = false) }
    }

    fun closeConversation() {
        trays.keys.toList().forEach(::dropTray)
        _state.update {
            it.copy(
                openConversationId = null, messages = emptyList(), waiting = emptyList(), endWanted = false,
                openThread = null, threadMessages = emptyList(), focus = null, around = null,
            )
        }
        viewModelScope.launch { refreshConversations() }
    }

    /** Opens the thread under a message in the open chat, [at] one of its messages or at its end. */
    fun openThread(rootId: String, at: String? = null) {
        _state.update { it.copy(openThread = rootId, threadMessages = emptyList(), focus = at?.let(::Focus)) }
        viewModelScope.launch {
            loadThread()
            // Its "new" count under the message in the chat goes.
            _state.value.openConversationId?.let { loadMessages(it) }
            refreshConversations()
        }
    }

    fun closeThread() {
        val state = _state.value
        if (state.openConversationId != null && state.openThread != null) dropTray(trayKey(state.openConversationId, state.openThread))
        // Further up in the chat, that's where one was.
        _state.update { it.copy(openThread = null, threadMessages = emptyList(), focus = it.around?.let { around -> Focus(around.messageId) }) }
        _state.value.openConversationId?.let { id -> viewModelScope.launch { loadMessages(id) } }
    }

    fun openSettings() {
        _state.update { it.copy(settingsOpen = true) }
        viewModelScope.launch { loadSettings() }
    }

    fun closeSettings() = _state.update { it.copy(settingsOpen = false) }

    fun dismissError() = _state.update { it.copy(error = null) }

    // ---- drafts ----

    /** One at a time and in order: the last one kept is the one that stays. */
    private val keepingDrafts = Mutex()

    suspend fun draft(conversationId: String, thread: String?): Draft? =
        keepingDrafts.withLock { runCatching { core { it.draft(conversationId, thread) } }.getOrNull() }

    fun keepDraft(conversationId: String, thread: String?, text: String, replyTo: String?) {
        viewModelScope.launch {
            keepingDrafts.withLock { runCatching { core { it.setDraft(conversationId, thread, text, replyTo) } } }
            // The list says so.
            if (thread == null && _state.value.openConversationId != conversationId) refreshConversations()
        }
    }

    // ---- messages ----

    fun send(conversationId: String, text: String, replyTo: String?, preview: NewPreview? = null, way: SendWay = SendWay()) =
        perform(conversationId, isMessage = true) { it.sendText(conversationId, text, options(replyTo, inThread = false, way), preview) }

    private fun options(replyTo: String?, inThread: Boolean, way: SendWay) =
        SendOptions(replyTo = replyTo, inThread = inThread, alsoInChat = inThread && way.alsoInChat, silent = way.silent, atMs = way.atMs)

    /**
     * Puts a message aside until its time ([way] has it). Returns whether that
     * worked: if not, its words belong back in the text box.
     */
    suspend fun sendLater(conversationId: String, text: String, replyTo: String?, inThread: Boolean, preview: NewPreview?, way: SendWay): Boolean = detached {
        try {
            core { it.sendText(conversationId, text, options(replyTo, inThread, way), preview) }
            showsNew(conversationId)
            true
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
            false
        } finally {
            laterChanged(conversationId)
        }
    }

    /** The messages that wait to go out, the next one first; in every chat but locked ones if [conversationId] is null. */
    suspend fun laterMessages(conversationId: String?): List<LaterMessage>? =
        runCatching { core { it.laterMessages(conversationId) } }.getOrNull()

    suspend fun changeLater(message: LaterMessage, text: String? = null, atMs: Long? = null) = withLater(message) { it.changeLater(message.id, text, atMs) }

    /** Doesn't wait any more. That's also our OK for one that can't go by itself. */
    suspend fun sendLaterNow(message: LaterMessage) = withLater(message, sends = true) { it.sendLaterNow(message.id) }

    suspend fun cancelLater(message: LaterMessage) = withLater(message) { it.cancelLater(message.id) }

    private suspend fun withLater(message: LaterMessage, sends: Boolean = false, work: (MessengerClient) -> Unit) = detached {
        try {
            core(work)
            if (sends) SentSound.play(getApplication<Application>())
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
        }
        laterChanged(message.conversationId)
    }

    /** What waits can be late as time passes, without a word from the server. */
    suspend fun lookAtWaiting() {
        _state.value.openConversationId?.let { readMessages(it) }
    }

    /** The chat is at its end. */
    fun atEnd() = _state.update { it.copy(endWanted = false) }

    // ---- finding ----

    /** The messages that fit what's looked for, the latest first: in one chat, or in all of them but locked ones. */
    internal suspend fun search(wish: SearchWish, conversationId: String?, after: String?): SearchPage? =
        runCatching { core { it.search(wish.words, conversationId, after, 40u, wish.only) } }.getOrNull()

    /** The messages in a chat with something of a [kind] in them, the latest first, from [before] on. */
    suspend fun shared(conversationId: String, kind: SharedKind, before: String?): SharedPage? =
        runCatching { core { it.shared(conversationId, kind, before, 60u) } }.getOrNull()

    // ---- saved messages and reminders ----

    /** What we saved, in one chat, or in all of them but locked ones if [conversationId] is null. */
    suspend fun savedMessages(conversationId: String?): List<SavedMessage>? =
        runCatching { core { it.savedMessages(conversationId) } }.getOrNull()

    /** When a message was sent, who has it and who read it. Null if it's gone. */
    suspend fun messageInfo(conversationId: String, messageId: String): MessageInfo? =
        runCatching { core { it.messageInfo(conversationId, messageId) } }.getOrNull()

    /** What the call a note in a chat is about was. */
    suspend fun callInfo(callId: String): CallInfo? = runCatching { core { it.callInfo(callId) } }.getOrNull()

    /** Saves a message for ourselves, with a reminder at [remindAtMs] or without one. */
    suspend fun save(conversationId: String, messageId: String, remindAtMs: Long?) =
        changeSaved(if (remindAtMs == null) "Saved" else "Reminder set for ${dayAndTimeWithin(remindAtMs)}") {
            it.saveMessage(conversationId, messageId, remindAtMs)
        }

    suspend fun unsave(messageId: String) = changeSaved("Removed from saved messages") { it.unsaveMessage(messageId) }

    /** Done with: these were ticked off in the list of what we saved. */
    suspend fun tickOff(messageIds: Set<String>) = changeSaved(null) { client -> messageIds.forEach(client::unsaveMessage) }

    /** The same as the list goes. */
    fun tickOffLater(messageIds: Set<String>) {
        if (messageIds.isNotEmpty()) viewModelScope.launch { tickOff(messageIds) }
    }

    private suspend fun changeSaved(done: String?, work: (MessengerClient) -> Unit) = detached {
        try {
            core(work)
            if (done != null) showToast(done)
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
        }
        Sending.now()
        refreshReminders()
        // The message says that it's saved.
        _state.value.openConversationId?.let { readMessages(it) }
        if (_state.value.openThread != null) readingThread()
    }

    // ---- messages that wait ----

    /** What waits in a chat is different now: the chat shows it, the other devices hear of it, and the phone wakes up for it. */
    private suspend fun laterChanged(conversationId: String) {
        Sending.now()
        if (_state.value.openConversationId == conversationId) {
            readMessages(conversationId)
            if (_state.value.openThread != null) readingThread()
        }
        refreshReminders()
        refreshConversations()
    }

    /**
     * Whom a message in a group can mention, for picking after "@". In a
     * [thread], `@everyone` isn't offered.
     */
    suspend fun mentionable(conversationId: String, thread: Boolean = false): Mentionable {
        val others = runCatching { members(conversationId) }.getOrDefault(emptyList()).filterNot { it.isMe }.map { it.username }.sorted()
        return Mentionable(others, everyone = if (thread || others.isEmpty()) null else others.size)
    }

    /** How many people `@everyone` in [text] notifies, when that's enough to ask first. */
    suspend fun everyoneToAskAbout(conversationId: String, text: String): Int? =
        runCatching { core { it.everyoneToAskAbout(conversationId, text) } }.getOrNull()?.toInt()

    /** Replies in the thread under [rootId]; the reply shows there, and in the chat only if [way] says so. */
    fun replyInThread(conversationId: String, rootId: String, text: String, preview: NewPreview? = null, way: SendWay = SendWay()) =
        perform(conversationId, isMessage = true) { it.sendText(conversationId, text, options(rootId, inThread = true, way), preview) }

    fun react(conversationId: String, messageId: String, emoji: String?) = perform(conversationId) {
        it.react(conversationId, messageId, emoji)
    }

    fun edit(conversationId: String, messageId: String, text: String) = perform(conversationId) {
        it.editMessage(conversationId, messageId, text)
    }

    fun delete(conversationId: String, messageId: String) = perform(conversationId) {
        it.deleteMessage(conversationId, messageId)
    }

    fun sendPoll(conversationId: String, poll: NewPoll, replyTo: String?, inThread: Boolean, way: SendWay = SendWay()) = perform(conversationId, isMessage = true) {
        it.sendPoll(conversationId, poll.question, poll.answers, poll.multiple, options(replyTo, inThread, way))
    }

    /** What one can do with the polls in a chat. */
    internal fun pollActions(conversationId: String) = PollActions(
        me = _state.value.account?.username.orEmpty(),
        vote = { message, choices -> perform(conversationId) { it.vote(conversationId, message.id, choices.map(Int::toUInt)) }.join() },
        close = { message -> perform(conversationId) { it.closePoll(conversationId, message.id) } },
    )

    // ---- shared expenses ----

    private val _moneyTurns = MutableStateFlow(0)

    /** Goes up whenever a balance may be another: what shows one reads it again. */
    val moneyTurns = _moneyTurns.asStateFlow()

    suspend fun expenses(conversationId: String): ExpenseList? = runCatching { core { it.expenses(conversationId) } }.getOrNull()

    suspend fun expenseHome(): ExpenseHome? = runCatching { core { it.expenseHome() } }.getOrNull()

    suspend fun lastUpi(): String? = runCatching { core { it.lastUpi() } }.getOrNull()

    /** Does something about an expense. The chat shows it, then it goes. Whether it went well. */
    private suspend fun money(conversationId: String?, isMessage: Boolean = false, action: (MessengerClient) -> Unit): Boolean {
        val went = try {
            core(action)
            if (isMessage) SentSound.play(getApplication<Application>())
            if (isMessage && conversationId != null) showsNew(conversationId)
            true
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
            false
        }
        Sending.now()
        if (conversationId != null && conversationId == _state.value.openConversationId) readMessages(conversationId)
        refreshConversations()
        return went
    }

    suspend fun addExpense(conversationId: String, expense: NewExpense) = money(conversationId, isMessage = true) { it.addExpense(conversationId, expense) }

    /** Null deletes it. */
    suspend fun changeExpense(conversationId: String, id: String, now: NewExpense?) = money(conversationId) { it.changeExpense(conversationId, id, now) }

    suspend fun restoreExpense(conversationId: String, id: String) = money(conversationId) { it.restoreExpense(conversationId, id) }

    suspend fun recordPayment(conversationId: String, other: String, iPaid: Boolean, currency: String, amount: ULong) =
        money(conversationId, isMessage = true) { it.recordPayment(conversationId, other, iPaid, currency, amount) }

    suspend fun settleWith(other: String, currency: String) = money(null, isMessage = true) { it.settleWith(other, currency) }

    suspend fun confirmPayment(conversationId: String, id: String, arrived: Boolean) = money(conversationId) { it.confirmPayment(conversationId, id, arrived) }

    suspend fun takeBackPayment(conversationId: String, id: String) = money(conversationId) { it.takeBackPayment(conversationId, id) }

    suspend fun shareUpi(conversationId: String, upi: String) = money(conversationId) { it.shareUpi(conversationId, upi) }

    suspend fun sendBalances(conversationId: String) = money(conversationId) { it.sendBalances(conversationId) }

    suspend fun askForBalances(conversationId: String, username: String) = money(conversationId) { it.askForBalances(conversationId, username) }

    /** What one can do with the expenses in a chat's messages. */
    internal fun moneyActions(conversationId: String, open: (MoneyView) -> Unit) = MoneyActions(
        me = _state.value.account?.username.orEmpty(),
        open = open,
        answer = { payment, arrived -> viewModelScope.launch { confirmPayment(conversationId, payment.id, arrived) } },
    )

    // ---- files ----

    fun trayKey(conversationId: String, thread: String?): String = if (thread == null) conversationId else "$conversationId/$thread"

    fun tray(key: String): AttachmentTray = trays.getOrPut(key) { AttachmentTray(key, getApplication<Application>(), viewModelScope) }

    private fun dropTray(key: String) {
        trays.remove(key)?.clear()
    }

    /** A picker is opening for [tray]; what it picks goes there. */
    fun pickingFor(tray: String) {
        pickingFor = tray
    }

    fun picked(uris: List<Uri>) {
        val key = pickingFor ?: return
        if (uris.isEmpty()) return
        if (key == CAMERA_TRAY) pickedForAChat(uris) else tray(key).addMedia(uris)
    }

    fun pickedFiles(uris: List<Uri>) {
        val key = pickingFor ?: return
        if (uris.isNotEmpty()) tray(key).addFiles(uris)
    }

    /** Taken or picked on the chats: it waits until a chat is picked for it. */
    fun tookForAChat(file: File, video: Boolean) = wait(Waiting(taken = file, video = video))

    fun pickedForAChat(uris: List<Uri>) = wait(Waiting(picked = uris))

    private fun wait(what: Waiting) {
        waiting?.taken?.delete()
        waiting = what
        _state.update { it.copy(waitsForAChat = true) }
    }

    /** It goes to [conversationId]: its chat opens with it above the text box. */
    fun sendWaiting(conversationId: String) {
        val what = waiting ?: return
        waiting = null
        _state.update { it.copy(waitsForAChat = false) }
        openConversation(conversationId)
        val tray = tray(conversationId)
        if (what.taken != null) tray.addCapture(what.taken, what.video) else tray.addMedia(what.picked)
    }

    fun dropWaiting() {
        waiting?.taken?.delete()
        waiting = null
        _state.update { it.copy(waitsForAChat = false) }
    }

    /**
     * Sends prepared files with [caption] as their text, maybe as a reply or
     * (with [inThread]) in the thread under [replyTo]. The message shows at
     * once; the files go up in the background. The core moves the files, and
     * any it didn't take are deleted.
     */
    fun sendMedia(conversationId: String, caption: String, files: List<NewAttachment>, replyTo: String?, inThread: Boolean, way: SendWay = SendWay()) {
        viewModelScope.launch {
            try {
                core { it.sendMedia(conversationId, caption, files, options(replyTo, inThread, way)) }
                SentSound.play(getApplication<Application>())
                showsNew(conversationId)
                if (unsentMedia == 0u) unsentMedia = 1u
                sendPendingMedia()
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
            MediaFiles.remove(files)
            loadMessages(conversationId)
            if (_state.value.openThread != null) loadThread()
            refreshConversations()
        }
    }

    fun sendVoiceNote(conversationId: String, note: VoiceNote, replyTo: String?, inThread: Boolean, way: SendWay = SendWay()) =
        sendMedia(conversationId, "", listOf(Preparation.voiceNote(note)), replyTo, inThread, way)

    /**
     * Uploads files waiting to go and sends their messages. Network errors
     * leave them for the next sync; the server refusing a file fails its
     * message, which then shows as not sent.
     */
    /** A message that couldn't be sent: try its files again, and sync. */
    fun retrySending() {
        sendPendingMedia()
        syncNow()
    }

    private fun sendPendingMedia() {
        if (client == null) return
        if (uploading) {
            uploadAgain = true
            return
        }
        uploading = true
        viewModelScope.launch {
            do {
                uploadAgain = false
                try {
                    core { it.sendPending() }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (e !is MessengerException.Network) _state.update { it.copy(error = e.userMessage) }
                }
                _state.value.openConversationId?.let { loadMessages(it) }
                if (_state.value.openThread != null) loadThread()
                refreshConversations()
                refreshBackup()
            } while (uploadAgain)
            uploading = false
        }
    }

    /** Fetches a file someone sent. [first] puts it ahead of those waiting: someone tapped it. */
    fun download(ref: AttachmentRef, first: Boolean = false) {
        if (ref in _state.value.fetching) {
            if (first && fetchQueue.remove(ref)) fetchQueue.addFirst(ref)
            return
        }
        _state.update { it.copy(fetching = it.fetching + ref) }
        if (first) fetchQueue.addFirst(ref) else fetchQueue.addLast(ref)
        runFetches()
    }

    /** A few at a time: each holds a thread while it waits on the network. */
    private fun runFetches() {
        while (fetchesRunning < 3 && fetchQueue.isNotEmpty() && client != null) {
            val ref = fetchQueue.removeFirst()
            fetchesRunning++
            viewModelScope.launch {
                try {
                    val path = core { it.downloadAttachment(ref.conversationId, ref.messageId, ref.position) }
                    updateAttachment(ref) { it.copy(state = AttachmentState.READY, path = path) }
                    fetched[ref] = path
                } catch (e: MessengerException.InvalidInput) {
                    // Gone from the server, damaged, or the message went.
                    updateAttachment(ref) { it.copy(state = AttachmentState.FAILED, error = e.userMessage) }
                } catch (e: MessengerException.Network) {
                    gotNoAnswer()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    // Tried again the next time the message is shown.
                } finally {
                    fetchesRunning--
                    _state.update { it.copy(fetching = it.fetching - ref) }
                    runFetches()
                }
            }
        }
    }

    /** Photos and voice messages come down as soon as they're seen; videos and other files wait for a tap. */
    private fun fetchAutomatically(conversationId: String, list: List<MessageView>) {
        for (message in list) {
            if (message.deleted) continue
            for (attachment in message.attachments) {
                val wanted = attachment.kind == AttachmentKind.PHOTO || attachment.kind == AttachmentKind.VOICE
                if (wanted && attachment.state == AttachmentState.REMOTE) {
                    download(AttachmentRef(conversationId, message.id, attachment.position))
                }
            }
        }
    }

    /** New photos and voice messages in chats that aren't open, so they're there when the chat is. */
    private suspend fun fetchNewMedia(conversationIds: List<String>) {
        for (id in conversationIds) {
            val recent = runCatching { core { it.messages(id, 30u) } }.getOrNull() ?: continue
            fetchAutomatically(id, recent)
        }
    }

    /** Shows a file's new state in the open chat and thread, without reading them again. */
    private fun updateAttachment(ref: AttachmentRef, change: (AttachmentView) -> AttachmentView) {
        fun patch(list: List<MessageView>) = list.map { message ->
            if (message.id != ref.messageId) {
                message
            } else {
                message.copy(attachments = message.attachments.map { if (it.position == ref.position) change(it) else it })
            }
        }
        _state.update { state ->
            if (state.openConversationId != ref.conversationId) {
                state
            } else {
                state.copy(messages = patch(state.messages), threadMessages = patch(state.threadMessages))
            }
        }
    }

    /** A new message of ours is at the chat's end, wherever one was in it. */
    private fun showsNew(conversationId: String) {
        val state = _state.value
        if (state.openConversationId == conversationId && state.openThread == null) leaveLookingBack()
    }

    /** Does something to a chat and shows it, then sends it. */
    private fun perform(conversationId: String, isMessage: Boolean = false, action: (MessengerClient) -> Unit): Job = viewModelScope.launch {
        try {
            core(action)
            if (isMessage) {
                SentSound.play(getApplication<Application>())
                showsNew(conversationId)
            }
        } catch (e: Exception) {
            _state.update { it.copy(error = e.userMessage) }
        }
        // It's on its way while the screen is still to show it.
        Sending.now()
        if (_state.value.openThread != null) readingThread()
        readMessages(conversationId)
        refreshConversations()
    }

    // ---- conversations (these throw so dialogs can show the error inline) ----

    suspend fun startDirectChat(username: String) {
        val id = core { it.startDirectChat(username) }
        Sending.now()
        refreshConversations()
        openConversation(id)
    }

    /**
     * Starts a 1:1 chat again after this device fell behind in it, and opens the new one, which carries on from the old.
     * Detached: the old chat is gone from the list before the new one opens, and the card that asked goes with it.
     */
    suspend fun startOver(conversationId: String) = detached {
        val id = core { it.startOver(conversationId) }
        Sending.now()
        refreshConversations()
        openConversation(id)
    }

    suspend fun createGroup(title: String, usernames: List<String>, look: GroupLook) {
        val id = core { it.createGroup(title, usernames, look.colour?.id ?: "", look.face.forCore()) }
        Sending.now()
        refreshConversations()
        openConversation(id)
    }

    /** Renames a group; everyone in it sees the new name. */
    suspend fun renameGroup(conversationId: String, title: String) {
        core { it.renameGroup(conversationId, title) }
        refreshConversations()
        loadMessages(conversationId)
    }

    /**
     * Changes a group's colour, and its picture if there's a [newFace];
     * everyone in it sees them. Returns whether it's done: offline, it waits.
     */
    suspend fun setLook(group: ConversationSummary, look: GroupLook, newFace: Boolean): Boolean {
        val picture = if (newFace) look.face.forCore() else NewGroupPicture.Same
        core { it.setGroupLook(group.id, look.colour?.id ?: "", picture) }
        refreshConversations()
        loadMessages(group.id)
        val now = _state.value.conversations.firstOrNull { it.id == group.id }
        return now?.colour != group.colour || now.picture != group.picture
    }

    /** Sends a copy of a message to up to five chats. */
    suspend fun forward(conversationId: String, messageId: String, to: List<String>) {
        core { it.forwardMessage(conversationId, messageId, to) }
        SentSound.play(getApplication<Application>())
        Sending.now()
        refreshConversations()
    }

    /** The safety number was compared: it stops showing as changed. */
    fun markSafetyChecked(conversationId: String) {
        viewModelScope.launch {
            runCatching { core { it.markSafetyChecked(conversationId) } }
            Sending.now()
            refreshConversations()
        }
    }

    suspend fun addMembers(conversationId: String, usernames: List<String>) {
        core { it.addMembers(conversationId, usernames) }
        refreshConversations()
        loadMessages(conversationId)
    }

    suspend fun removeMember(conversationId: String, username: String) {
        core { it.removeMember(conversationId, username) }
        refreshConversations()
        loadMessages(conversationId)
    }

    /** Leaves a chat. The others see it once one of them is online; until then it shows as leaving. */
    suspend fun leave(conversationId: String) = detached {
        core { it.leaveConversation(conversationId) }
        Sending.now()
        refreshConversations()
        readMessages(conversationId)
    }

    // ---- what this device does with each chat ----

    /** Opens a chat; a locked one asks for the fingerprint, face or screen lock first. */
    fun openChat(conversation: ConversationSummary) {
        afterUnlock = null
        if (conversation.locked) lock.askToOpenChat(conversation.id, _state.value.profiles.nameOf(conversation)) else openConversation(conversation.id)
    }

    fun showError(message: String) {
        _state.update { it.copy(error = message) }
    }

    private fun chatAction(done: String? = null, work: (MessengerClient) -> Unit) {
        viewModelScope.launch {
            try {
                core(work)
                done?.let(::showToast)
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
            Sending.now()
            refreshConversations()
        }
    }

    private var toastJob: kotlinx.coroutines.Job? = null

    fun showToast(text: String) {
        toastJob?.cancel()
        _state.update { it.copy(toast = text) }
        toastJob = viewModelScope.launch {
            kotlinx.coroutines.delay(1700)
            _state.update { it.copy(toast = null) }
        }
    }

    fun exitGroup(id: String) {
        viewModelScope.launch { runCatching { leave(id) }.onFailure { e -> _state.update { it.copy(error = e.userMessage) } } }
    }

    // ---- vanish mode ----

    fun setVanishMode(id: String, on: Boolean) {
        viewModelScope.launch {
            try {
                core { it.setVanishMode(id, on) }
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            }
            Sending.now()
            if (_state.value.openConversationId == id) readMessages(id)
            refreshConversations()
        }
    }

    /** The chat left the screen: seen vanish-mode messages go. */
    fun closeChat(id: String) {
        viewModelScope.launch {
            runCatching { core { it.closeConversation(id) } }
            Sending.now()
            refreshConversations()
        }
    }

    /** The user took a screenshot with this chat open. */
    fun reportScreenshot(id: String) {
        viewModelScope.launch {
            runCatching { core { it.reportScreenshot(id) } }
            Sending.now()
            if (_state.value.openConversationId == id) readMessages(id)
        }
    }

    fun setPinned(id: String, pinned: Boolean) {
        if (pinned && _state.value.conversations.count { it.pinned && !it.archived } >= 5) {
            showToast("Five pins is the max. Unpin one first")
            return
        }
        chatAction(if (pinned) "Pinned to the top" else "Unpinned") { it.setPinned(id, pinned) }
    }

    /** Picks what's drawn on its card while it's pinned. Null: the app picks. */
    fun setIcon(id: String, icon: String?) = chatAction { it.setIcon(id, icon) }

    /** Picks the colour of that card. Null: the app picks. */
    fun setCardColour(id: String, colour: String?) = chatAction { it.setCardColour(id, colour) }

    fun setArchived(id: String, archived: Boolean) =
        chatAction(if (archived) "Archived. It’s under the Archived filter" else "Back in your chats") { it.setArchived(id, archived) }

    /** Mutes for [durationMs], or for always with null. */
    fun mute(id: String, durationMs: Long?) =
        chatAction(
            when (durationMs) {
                null -> "Muted always"
                8 * HOUR_MS -> "Muted for 8 hours"
                7 * 24 * HOUR_MS -> "Muted for 1 week"
                else -> "Muted"
            },
        ) { it.muteConversation(id, durationMs?.let { d -> System.currentTimeMillis() + d } ?: mutedForever()) }

    fun unmute(id: String) = chatAction("Unmuted") { it.muteConversation(id, null) }

    /** What a group notifies for, unless it's muted. */
    fun setLevel(id: String, level: NotificationLevel) =
        chatAction(if (level == NotificationLevel.ALL) "Notifying you about all messages" else "Notifying you about mentions and replies") {
            it.setNotificationLevel(id, level)
        }

    /** Words that count as a mention of us in a group. */
    suspend fun keywords(): List<String> = runCatching { core { it.keywords() } }.getOrDefault(emptyList())

    /** Adds a keyword. Returns what's wrong with it, if anything is. */
    suspend fun addKeyword(word: String): String? =
        runCatching { core { it.addKeyword(word) } }.also { Sending.now() }.exceptionOrNull()?.userMessage

    suspend fun removeKeyword(word: String): String? =
        runCatching { core { it.removeKeyword(word) } }.also { Sending.now() }.exceptionOrNull()?.userMessage

    fun setLocked(id: String, locked: Boolean) = chatAction { it.setLocked(id, locked) }

    fun setRead(id: String, read: Boolean) {
        if (read) Notifier.cancel(getApplication<Application>(), id)
        chatAction(if (read) "Marked as read" else "Marked as unread") { if (read) it.markRead(id) else it.markUnread(id) }
    }

    fun setBlocked(username: String, blocked: Boolean) = chatAction(if (blocked) "Blocked" else "Unblocked. They aren’t told") { it.setBlocked(username, blocked) }

    /**
     * Reports someone to whoever looks after the server, and blocks them too
     * if [block]. With [withMessage], what they wrote goes along. Returns what
     * went wrong, if anything.
     */
    suspend fun report(target: ReportTarget, reason: ReportReason, note: String, withMessage: Boolean, block: Boolean): String? = try {
        core {
            it.report(target.username, reason, note, target.conversationId.takeIf { withMessage }, target.message?.id.takeIf { withMessage })
            if (block) it.setBlocked(target.username, true)
        }
        Sending.now()
        refreshConversations()
        showToast("Reported to @${_state.value.reportsTo}")
        null
    } catch (e: Exception) {
        e.userMessage
    }

    /** What to say about a link before it opens, and whether to ask at all. */
    suspend fun checkLink(url: String): LinkCheck? = try {
        core { it.checkLink(url) }
    } catch (e: Exception) {
        _state.update { it.copy(error = e.userMessage) }
        null
    }

    /** Opens this link's site without asking from now on. */
    fun trustSite(url: String) {
        viewModelScope.launch { runCatching { core { it.trustSite(url) } } }
    }

    suspend fun trustedSites(): List<String> = runCatching { core { it.trustedSites() } }.getOrDefault(emptyList())

    suspend fun askAboutAllSites() {
        runCatching { core { it.askAboutAllSites() } }
    }

    /** Everyone this account has blocked. */
    suspend fun blockedUsers(): List<String> = runCatching { core { it.blockedUsers() } }.getOrDefault(emptyList())

    fun clearChat(id: String) {
        chatAction { it.clearConversation(id) }
        if (_state.value.openConversationId == id) viewModelScope.launch { loadMessages(id) }
    }

    fun deleteChat(id: String) {
        if (_state.value.openConversationId == id) closeConversation()
        Notifier.cancel(getApplication<Application>(), id)
        chatAction { it.deleteConversation(id) }
    }

    suspend fun members(conversationId: String): List<MemberView> = core { it.members(conversationId) }

    /** Who's in a group, in one line: by name, then us. */
    suspend fun people(conversationId: String): String? {
        val members = runCatching { members(conversationId) }.getOrNull() ?: return null
        val names = members.filter { !it.isMe }.map { _state.value.profiles.nameOf(it.username) }.sortedWith(String.CASE_INSENSITIVE_ORDER)
        // More than fit on a line anyway.
        return (names.take(20) + if (members.any { it.isMe }) listOf("You") else emptyList()).joinToString(", ")
    }

    suspend fun safetyNumber(conversationId: String): SafetyNumber = core { it.safetyNumber(conversationId) }

    /** The chat's state right now, to compare with everyone in it. */
    suspend fun chatCheck(conversationId: String): ChatCheck = core { it.chatCheck(conversationId) }

    private fun whileBusy(work: suspend () -> Unit) {
        viewModelScope.launch {
            _state.update { it.copy(busy = true) }
            try {
                work()
            } catch (e: Exception) {
                _state.update { it.copy(error = e.userMessage) }
            } finally {
                _state.update { it.copy(busy = false) }
            }
        }
    }

    private companion object {
        const val KEY_SERVER = "serverUrl"
        const val KEY_CALLS = "callsOffered"
        const val KEY_EXPENSES_TAB = "tabs.expenses"
        const val KEY_OLDEST = "update.oldest"
        const val KEY_CLOSED_UPDATE = "update.closed"
        const val TIPS = "tips"
        const val KEY_DISMISSED = "dismissed"
    }
}

/**
 * These, but what's as it was [before] is the object from there, and all of
 * them are if nothing is new: Compose draws again whatever is another object,
 * and the core makes new ones each time.
 */
private fun <T, K> List<T>.keeping(before: List<T>, id: (T) -> K, same: (T, T) -> Boolean = { a, b -> a == b }): List<T> {
    val known = before.associateBy(id)
    val kept = map { now -> known[id(now)]?.takeIf { same(it, now) } ?: now }
    return if (kept.size == before.size && kept.indices.all { kept[it] === before[it] }) before else kept
}

/** Whether it's the same message, with the same in it. Arrays are only ever equal to themselves, so it's their bytes that count. */
private fun MessageView.isAs(other: MessageView): Boolean {
    if (attachments.isEmpty() || attachments.size != other.attachments.size) return this == other
    return copy(attachments = other.attachments) == other && attachments.zip(other.attachments).all { (a, b) ->
        a.copy(thumbnail = b.thumbnail, waveform = b.waveform) == b &&
            a.thumbnail.contentEquals(b.thumbnail) && a.waveform.contentEquals(b.waveform)
    }
}

/**
 * Reads something one time after the other, so that an older reading never
 * replaces a newer one. Whoever asks while it's being read waits for the next
 * reading, with everyone else who does: what was just done is always in it.
 */
private class Rereading(private val scope: CoroutineScope, private val read: suspend () -> Unit) {
    private var running: Job? = null
    private var next: Job? = null

    suspend operator fun invoke() {
        val reading = next ?: scope.launch(start = CoroutineStart.LAZY) {
            running?.join()
            running = next
            next = null
            read()
        }.also { next = it }
        reading.join()
    }
}

/** Splits "alice, bob carol" into usernames. */
fun parseUsernames(text: String): List<String> =
    text.split(',', ' ', '\n', '\t').map { it.trim().lowercase() }.filter { it.isNotEmpty() }

private const val HOUR_MS = 3_600_000L
