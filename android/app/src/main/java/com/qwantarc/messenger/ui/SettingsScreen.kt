package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.border
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.em
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.draw.drawBehind
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.foundation.layout.height
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.layout.Layout
import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.qwantarc.messenger.AppLock
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.calls.CallNotifications
import com.qwantarc.messenger.core.AccountInfo
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.SafetyNumber
import com.qwantarc.messenger.core.coreVersion
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Push
import com.qwantarc.messenger.userMessage
import kotlinx.coroutines.launch

private const val MAIN = "main"
private const val SAFETY_NUMBERS = "safety"
private const val SAFETY_NUMBER = "safety:" // + conversation id
private const val DELETE_ACCOUNT = "delete"
private const val RECOVERY_KEY = "recovery-key"
private const val PROFILE = "profile"
private const val ACCOUNT = "account"
private const val PRIVACY = "privacy"
private const val CHATS = "chats"
private const val NOTIFICATIONS = "notifications"
private const val KEYWORDS = "keywords"
private const val SECURITY = "security"
private const val RECOVERY = "recovery"
private const val BACKUP = "backup"
private const val BLOCKED = "blocked"
private const val LINKED_DEVICES = "devices"
private const val LINK_DEVICE = "link-device"
private const val CONNECT_CLAUDE = "connect-claude"
private const val CONNECTOR = "connector:" // + its id
private const val RESET_IDENTITY = "reset-identity"
private const val INVITE = "invite"
private const val LATER = "later"
private const val SAVED = "saved"
private const val STATUS = "status:" // + the page it was opened from

private fun pageOf(place: SettingsPlace): String = when (place) {
    SettingsPlace.Profile -> PROFILE
    SettingsPlace.Status -> STATUS + MAIN
    SettingsPlace.Look -> CHATS
    SettingsPlace.Notifications -> NOTIFICATIONS
    SettingsPlace.Keywords -> KEYWORDS
    SettingsPlace.Privacy -> PRIVACY
    SettingsPlace.Blocked -> BLOCKED
    SettingsPlace.Security -> SECURITY
    SettingsPlace.SafetyNumbers -> SAFETY_NUMBERS
    SettingsPlace.Devices -> LINKED_DEVICES
    SettingsPlace.Account -> ACCOUNT
    SettingsPlace.RecoveryKey -> RECOVERY
    SettingsPlace.Backup -> BACKUP
    SettingsPlace.Invite -> INVITE
    SettingsPlace.Later -> LATER
    SettingsPlace.Saved -> SAVED
    SettingsPlace.ResetIdentity -> RESET_IDENTITY
    SettingsPlace.Delete -> DELETE_ACCOUNT
    // Not pages: one's asked about, the others are on the server.
    SettingsPlace.Remove, SettingsPlace.Terms, SettingsPlace.PrivacyPolicy, SettingsPlace.Expenses -> MAIN
}

/** The pages the first page's rows open. */
private val CATEGORIES = setOf(PROFILE, ACCOUNT, PRIVACY, SECURITY, CHATS, NOTIFICATIONS)

/**
 * Account, privacy and security. One screen with a few pages; the page is
 * saved, so rotating the phone keeps it.
 */
@Composable
fun SettingsScreen(state: UiState, model: AppViewModel, lock: AppLock.State, onTurnOnLock: () -> Unit) {
    val account = state.account ?: return
    var page by rememberSaveable { mutableStateOf(MAIN) }
    // What's being looked for on the first page; it's there again on the way back.
    var query by rememberSaveable { mutableStateOf<String?>(null) }
    var found by rememberSaveable { mutableStateOf<String?>(null) }
    // A page that was found leads back to the results, not to the page above it.
    fun above(parent: String): () -> Unit = { page = if (page == found) MAIN else parent }

    when {
        page == SAFETY_NUMBERS -> SafetyNumbersScreen(state, model, onBack = { page = MAIN }) { page = SAFETY_NUMBER + it }
        page.startsWith(SAFETY_NUMBER) -> {
            val id = page.removePrefix(SAFETY_NUMBER)
            val title = state.conversations.firstOrNull { it.id == id }?.title ?: ""
            SafetyNumberScreen(id, title, state, model) { page = SAFETY_NUMBERS }
        }
        page == RECOVERY -> RecoveryKeySettings(state, model) { page = MAIN }
        page == BACKUP -> ChatBackupPage(state, model) { page = MAIN }
        page == BLOCKED -> BlockedScreen(model, above(PRIVACY))
        page == KEYWORDS -> KeywordsScreen(model, back = if (page == found) "You" else "Notifications", onBack = above(NOTIFICATIONS))
        page == DELETE_ACCOUNT -> DeleteAccountPage(account.username, model) { page = MAIN }
        page == LINKED_DEVICES -> LinkedDevicesPage(
            model,
            onLink = { page = LINK_DEVICE },
            onConnect = { page = CONNECT_CLAUDE },
            onConnector = { page = CONNECTOR + it },
        ) { page = MAIN }
        page == LINK_DEVICE -> LinkDevicePage(state, model) { page = LINKED_DEVICES }
        page == CONNECT_CLAUDE -> LinkDevicePage(state, model, claude = true) { page = LINKED_DEVICES }
        page.startsWith(CONNECTOR) -> ConnectorPage(page.removePrefix(CONNECTOR), state, model) { page = LINKED_DEVICES }
        page == RESET_IDENTITY -> ResetIdentityPage(model, above(ACCOUNT))
        page == INVITE -> InvitePage(state, model) { page = MAIN }
        page == SAVED -> SavedPage(state, model, conversationId = null, back = "You", onBack = { page = MAIN }, onOpen = model::go)
        page == LATER -> LaterPage(state, model, back = "You") { page = MAIN }
        page.startsWith(STATUS) -> {
            val from = page.removePrefix(STATUS)
            StatusPage(state, model, back = if (from == PROFILE) "Profile" else "You") { page = from }
        }
        page == RECOVERY_KEY -> {
            val key = state.unconfirmedRecoveryKey
            // Confirming clears the key, which brings Settings back.
            LaunchedEffect(key) { if (key == null) page = ACCOUNT }
            if (key != null) {
                RecoveryKeyScreen(
                    recoveryKey = key,
                    busy = state.busy,
                    isReplacement = true,
                    onBack = { page = ACCOUNT },
                    onConfirm = model::confirmRecoveryKeySaved,
                )
            }
        }
        else -> MainPage(
            state, account, model, lock, onTurnOnLock, page,
            query = query,
            onQuery = { query = it },
            onFound = { found = it; page = it },
        ) { found = null; page = it }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MainPage(
    state: UiState,
    account: AccountInfo,
    model: AppViewModel,
    lock: AppLock.State,
    onTurnOnLock: () -> Unit,
    category: String,
    /** What's being looked for; null while nothing is. */
    query: String?,
    onQuery: (String?) -> Unit,
    onFound: (String) -> Unit,
    open: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmNewKey by remember { mutableStateOf(false) }
    var confirmRemove by remember { mutableStateOf(false) }
    var pickTimeout by remember { mutableStateOf(false) }

    fun perform(work: suspend () -> Unit) {
        working = true
        scope.launch {
            try {
                work()
                error = null
            } catch (e: Exception) {
                error = e.userMessage
            } finally {
                working = false
            }
        }
    }

    val back: () -> Unit = {
        when {
            category in CATEGORIES -> open(MAIN)
            query != null -> onQuery(null)
            else -> model.closeSettings()
        }
    }
    BackHandler(onBack = back)
    val t = tones()
    val appearance = LocalAppearance.current
    val safetyChats = state.conversations.count { it.kind == ConversationKind.DIRECT && it.active }
    val safetyCount = if (safetyChats == 1) "1 chat" else "$safetyChats chats"
    val host = runCatching { java.net.URI(account.serverUrl).host }.getOrNull() ?: account.serverUrl
    val context = LocalContext.current
    // The server's own, in the browser.
    fun openPage(page: String) = openLink(context, serverPage(account.serverUrl, page))
    LaunchedEffect(Unit) { model.refreshBackup() }
    val backupRow: @Composable () -> Unit = {
        if (state.backupsOffered) {
            KitRow("Chat backup", modifier = Modifier.clickable(role = Role.Button) { open(BACKUP) }) {
                backupPill(state.backup)?.let { (text, fine) -> if (fine) KitPill(text) else KitPill(text, Kit.NotOk) }
                KitChevron()
            }
        }
    }
    val recoveryPill: @Composable () -> Unit = {
        if (state.unconfirmedRecoveryKey != null) KitPill("Not written down", Kit.NotOk) else KitPill("Written down")
    }
    when (category) {
        PROFILE -> KitPage("Profile", back) { ProfilePage(state, model) { open(STATUS + PROFILE) } }
        CHATS -> KitPage("Chats and appearance", back) { LookPage(state, model) }
        NOTIFICATIONS -> KitPage("Notifications", back) { NotificationsSection(appLockOn = lock.enabled) { open(KEYWORDS) } }
        PRIVACY -> KitPage("Privacy", back) {
            KitCard {
                SwitchRow("Read receipts", checked = state.privacy.readReceipts) {
                    model.setPrivacy(state.privacy.copy(readReceipts = it))
                }
                SwitchRow("Typing indicators", checked = state.privacy.typingIndicators) {
                    model.setPrivacy(state.privacy.copy(typingIndicators = it))
                }
            }
            KitFoot("Read receipts say when a message reached you and when you read it. These go both ways: turn one off and you won’t see it from others either.")
            KitGap()
            KitCard {
                SwitchRow("Link previews", checked = state.linkPreviews) { model.setLinkPreviews(it) }
            }
            KitFoot("Shows what links lead to: a title, a few words and a picture. When you write a link, this device gets them from the site, so the site sees your internet address, even before you send. They go along encrypted. If a link you’re sent came without one, this device asks the site too, but only well-known ones like YouTube. Any other could be the sender’s, so it isn’t contacted until you open the link.")
            TrustedSites(model)
            KitGap()
            KitCard {
                KitRow("Blocked", hint = "People who can't message you", modifier = Modifier.clickable(role = Role.Button) { open(BLOCKED) }) { KitChevron() }
            }
        }
        SECURITY -> KitPage("Security", back) {
            KitCard {
                SwitchRow(
                    "App lock",
                    supporting = "Unlock with your fingerprint, face or screen lock",
                    checked = lock.enabled,
                    enabled = !lock.authenticating,
                ) { on -> if (on) onTurnOnLock() else model.lock.turnOff() }
                if (lock.enabled) {
                    KitRow("Lock after", modifier = Modifier.clickable(role = Role.Button) { pickTimeout = true }) {
                        KitValueText(lock.timeout.label)
                        KitChevron()
                    }
                }
                SwitchRow("Hide in recent apps", checked = lock.hideInRecents) { model.lock.setHideInRecents(it) }
                SwitchRow(
                    "Block screenshots and screen sharing",
                    supporting = "On Android and the Mac",
                    checked = lock.blockScreenshots,
                ) { model.lock.setBlockScreenshots(it) }
            }
            lock.error?.let { KitFoot(it, color = t.danger) }
            if (lock.hideInRecents && !lock.blockScreenshots && Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                KitFoot("On this version of Android, hiding the app in recent apps also blocks screenshots.")
            }
            KitGap()
            KitCard {
                SwitchRow("Panic wipe", supporting = "Triple-tap “Chats” to erase this phone instantly", checked = lock.panicWipe) {
                    model.lock.setPanicWipe(it)
                }
            }
            KitFoot("No confirmation, no network, nothing sent. Your recovery key brings the account back, and the chats that are in your chat backup.")
            KitCard {
                KitRow("Safety numbers", modifier = Modifier.clickable(role = Role.Button) { open(SAFETY_NUMBERS) }) {
                    KitValueText(safetyCount)
                    KitChevron()
                }
            }
            KitFoot("Compare a safety number with a friend in person to be sure nobody is in the middle of your chat.")
        }
        ACCOUNT -> KitPage("Account", back) {
            KitCard {
                KitRow("Username", hint = "Yours for good. Deleting the account frees it") { KitValueText("@${account.username}") }
                KitRow("Recovery key", modifier = Modifier.clickable(role = Role.Button) { open(RECOVERY) }) { recoveryPill(); KitChevron() }
                backupRow()
                ValueRow("Server", host)
                ValueRow("Account ID", account.accountId, monospace = true)
            }
            KitGap()
            KitCard {
                KitButton("Reset identity", color = t.danger, weight = FontWeight.SemiBold, centred = true, enabled = !working) { open(RESET_IDENTITY) }
            }
            KitFoot("Only for a stolen device. Your contacts will see a new safety number afterwards.")
        }
        else -> if (query != null) HeaderPage(
            header = {
                SearchBar("Search settings", query, onQuery, Modifier.statusBarsPadding().padding(start = 16.dp, end = 12.dp, top = 8.dp)) { onQuery(null) }
            },
        ) { top ->
            HomeGround(Modifier.matchParentSize())
            Column(Modifier.fillMaxSize().verticalScroll(top.scroll).imePadding().padding(top).padding(start = 16.dp, end = 16.dp, bottom = 120.dp)) {
                SettingsResults(query, state.terms, state.backupsOffered) { place ->
                    when (place) {
                        SettingsPlace.Remove -> confirmRemove = true
                        SettingsPlace.Expenses -> model.openExpenses()
                        SettingsPlace.Terms -> openPage(TERMS)
                        SettingsPlace.PrivacyPolicy -> openPage(PRIVACY_POLICY)
                        else -> onFound(pageOf(place))
                    }
                }
            }
        } else HeaderPage(
            header = {
                Row(Modifier.fillMaxWidth().statusBarsPadding().padding(start = 20.dp, end = 16.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("You", style = displayStyle(30.sp), color = t.text, modifier = Modifier.weight(1f).semantics { heading() })
                    RoundButton(Glyphs.Search, "Search settings") { onQuery("") }
                }
            },
        ) { top ->
            HomeGround(Modifier.matchParentSize())
            Column(
                Modifier.fillMaxSize().verticalScroll(top.scroll).padding(top)
                    .padding(start = 16.dp, end = 16.dp, bottom = 120.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                MeCard(account.username, state.online, onEdit = { open(PROFILE) }, onStatus = { open(STATUS + MAIN) })
                KitCard(radius = 24.dp, inset = 64.dp) {
                    val later = state.conversations.sumOf { if (it.locked) 0 else it.later.toInt() }
                    CategoryRow("Saved messages", "What you kept, and reminders", "", Glyphs.Bookmark, Palette.TileYellow) { open(SAVED) }
                    CategoryRow("Messages to send later", "What waits for its time", if (later > 0) "$later" else "", Glyphs.Clock, Palette.TilePeach) { open(LATER) }
                    CategoryRow("Expenses", "Who owes whom", "", Glyphs.RupeeFilled, Palette.TileMint) { model.openExpenses() }
                }
                KitLabel("Settings")
                KitCard(radius = 24.dp, inset = 64.dp) {
                    CategoryRow("Chats and appearance", "Theme, ink, paper", appearance.ink.label, Glyphs.Palette, Palette.TileYellow) { open(CHATS) }
                    CategoryRow("Notifications", "Names and messages, delivery", "", Glyphs.Bell, Palette.TilePeach) { open(NOTIFICATIONS) }
                    CategoryRow("Privacy", "Read receipts, typing, links", "", Glyphs.Eye, Palette.TileLavender) { open(PRIVACY) }
                    CategoryRow("Security", "App lock, panic wipe", if (lock.enabled) "On" else "Off", Glyphs.Lock, Palette.TileMint) { open(SECURITY) }
                    CategoryRow("Linked devices", "Your phone, computer, and Claude", "", Glyphs.Devices, Palette.TileApricot) { open(LINKED_DEVICES) }
                    CategoryRow("Account", "Username, recovery key, chat backup", "", Glyphs.Key, Palette.TileSky) { open(ACCOUNT) }
                }
                KitLabel("Account")
                KitCard(radius = 24.dp) {
                    KitRow("Recovery key", modifier = Modifier.clickable(role = Role.Button) { open(RECOVERY) }) { recoveryPill(); KitChevron() }
                    backupRow()
                    ValueRow("Server", host)
                    KitRow("Invite someone", hint = "A code to sign up with", modifier = Modifier.clickable(role = Role.Button) { open(INVITE) }) {
                        KitChevron()
                    }
                    KitRow("Safety numbers", modifier = Modifier.clickable(role = Role.Button) { open(SAFETY_NUMBERS) }) {
                        KitValueText(safetyCount)
                        KitChevron()
                    }
                }
                if (state.terms) {
                    KitCard(radius = 24.dp) {
                        KitRow("Privacy policy", modifier = Modifier.clickable(role = Role.Button) { openPage(PRIVACY_POLICY) }) { KitChevron() }
                        KitRow("Terms", modifier = Modifier.clickable(role = Role.Button) { openPage(TERMS) }) { KitChevron() }
                    }
                }
                KitCard(radius = 24.dp) {
                    KitButton("Remove from this device", weight = FontWeight.Medium, centred = true, height = 56.dp, enabled = !working) { confirmRemove = true }
                    KitButton("Delete account", color = t.danger, weight = FontWeight.SemiBold, centred = true, height = 56.dp, enabled = !working) { open(DELETE_ACCOUNT) }
                }
                if (working) {
                    Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                    }
                }
                error?.let { KitFoot(it, color = t.danger) }
                Text(
                    "Qchat ${coreVersion()} · MLS encryption with a post-quantum key exchange",
                    color = t.secondary,
                    fontSize = 12.5.sp,
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp),
                )
            }
        }
    }

    if (confirmNewKey) {
        AlertDialog(
            onDismissRequest = { confirmNewKey = false },
            title = { Text("Create a new recovery key?") },
            text = { Text("Your current recovery key will stop working.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmNewKey = false
                    perform {
                        model.newRecoveryKey()
                        open(RECOVERY_KEY)
                    }
                }) { Text("Create new key") }
            },
            dismissButton = { TextButton(onClick = { confirmNewKey = false }) { Text("Cancel") } },
        )
    }

    if (confirmRemove) {
        AlertDialog(
            onDismissRequest = { confirmRemove = false },
            title = { Text("Remove your account from this device?") },
            text = { Text("You'll leave all your chats on this device. To sign in again you need your recovery key. Only messages in your chat backup come back.") },
            confirmButton = {
                TextButton(
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        confirmRemove = false
                        perform { model.removeFromDevice() }
                    },
                ) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { confirmRemove = false }) { Text("Cancel") } },
        )
    }

    if (pickTimeout) {
        PickOne("Lock", AppLock.Timeout.entries, lock.timeout, { it.label }, onPick = model.lock::setTimeout) { pickTimeout = false }
    }
}

/** A choice between a few things, in a dialog that goes once one is picked. */
@Composable
private fun <T> PickOne(title: String, options: List<T>, picked: T?, label: (T) -> String, onPick: (T) -> Unit, onDone: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(title) },
        text = {
            Column {
                options.forEach { option ->
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .selectable(selected = option == picked, role = Role.RadioButton) {
                                onPick(option)
                                onDone()
                            }
                            .padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = option == picked, onClick = null)
                        Spacer(Modifier.width(12.dp))
                        Text(label(option))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Cancel") } },
    )
}

/**
 * Notifications: a push that says only "wake up", through Google's service
 * or a UnifiedPush app; the app then fetches and decrypts what's new itself.
 */
@Composable
private fun NotificationsSection(appLockOn: Boolean, onKeywords: () -> Unit) {
    val context = LocalContext.current
    val status by Push.status.collectAsStateWithLifecycle()
    var enabled by remember { mutableStateOf(Push.isEnabled(context)) }
    var previews by remember { mutableStateOf(Push.showsPreviews(context)) }
    var allowed by remember { mutableStateOf(Notifier.allowed(context)) }
    var lightsUp by remember { mutableStateOf(CallNotifications.mayShowOverLock(context)) }
    var services by remember { mutableStateOf(Push.services(context)) }
    var service by remember { mutableStateOf(Push.likelyService(context)) }
    var pickService by remember { mutableStateOf(false) }
    val google = services.firstOrNull { Push.isGoogle(context, it) }
    val throughGoogle = service != null && service == google
    val name = service?.let { Push.nameOf(context, it) }
    val askToNotify = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        allowed = Notifier.allowed(context)
        // Until Android allowed them, nothing registered.
        if (allowed) context.findActivity()?.let(Push::start)
    }
    // Back from Android's settings or a distributor app: look again.
    LifecycleResumeEffect(Unit) {
        allowed = Notifier.allowed(context)
        lightsUp = CallNotifications.mayShowOverLock(context)
        services = Push.services(context)
        service = Push.likelyService(context)
        onPauseOrDispose { }
    }
    LaunchedEffect(status) { service = Push.likelyService(context) }
    fun retry() {
        context.findActivity()?.let { Push.start(it) }
    }
    fun use(picked: String) {
        context.findActivity()?.let { Push.use(it, picked) }
    }

    KitCard {
        SwitchRow("Notifications", checked = enabled) { on ->
            enabled = on
            val activity = context.findActivity()
            if (on && activity != null) {
                Push.turnOn(activity)
                if (!Notifier.allowed(context) && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
                }
            } else {
                Push.turnOff(context)
                Notifier.cancelAll(context)
            }
        }
        if (enabled) {
            if (!allowed) {
                ListItem(
                    headlineContent = { Text("Blocked by Android") },
                    supportingContent = { Text("Qchat isn't allowed to show notifications on this phone.") },
                    leadingContent = { Icon(Glyphs.Warning, contentDescription = null, tint = Color(0xFFE5940B)) },
                )
                ActionRow("Allow in Android settings") { runCatching { context.startActivity(Notifier.settingsIntent(context)) } }
            } else if (!lightsUp) {
                ListItem(
                    headlineContent = { Text("Calls don't light up a locked phone") },
                    supportingContent = { Text("They ring, but the screen stays dark until Qchat may show them full screen.") },
                    leadingContent = { Icon(Glyphs.Warning, contentDescription = null, tint = Color(0xFFE5940B)) },
                )
                ActionRow("Allow in Android settings") { runCatching { context.startActivity(CallNotifications.overLockSettings(context)) } }
            }
            when (status) {
                Push.Status.On -> {
                    val choice = services.size > 1
                    KitRow(
                        "Delivery",
                        hint = name?.let { "Through $it" },
                        modifier = if (choice) Modifier.clickable(role = Role.Button) { pickService = true } else Modifier,
                    ) {
                        KitValueText("Instant")
                        if (choice) KitChevron()
                    }
                }
                Push.Status.Connecting -> ListItem(
                    headlineContent = { Text("Connecting…") },
                    leadingContent = { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) },
                )
                Push.Status.NoDistributor -> if (google != null) {
                    HelperCard(
                        title = "Instant notifications",
                        text = "Google's service on this phone can wake Qchat when something arrives. " +
                            "It sees that a message or a call came, never what it says or whom it's from.",
                    )
                    ActionRow("Use Google's service") { use(google) }
                } else {
                    HelperCard(
                        title = "Instant notifications without Google",
                        text = "Qchat is woken by a UnifiedPush app, which keeps one connection open for all your apps. " +
                            "Install one, such as ntfy (from F-Droid or ntfy.sh), then come back here. " +
                            "Until then, new messages show up while Qchat is open or still running in the background.",
                    )
                    ActionRow("Check again") { retry() }
                }
                Push.Status.Failed -> {
                    ListItem(
                        headlineContent = { Text("Not connected") },
                        supportingContent = {
                            Text(
                                when {
                                    throughGoogle -> "Google's service or the server didn't answer. Qchat keeps trying by itself."
                                    name != null -> "$name or the server didn't take the registration. Check that $name is set up, then try again."
                                    else -> "The push app or the server didn't take the registration."
                                },
                            )
                        },
                        leadingContent = { Icon(Glyphs.Warning, contentDescription = null, tint = Color(0xFFE5940B)) },
                    )
                    ActionRow("Try again") { retry() }
                    if (services.size > 1) ActionRow("Choose who delivers") { pickService = true }
                }
                Push.Status.Off -> Unit
            }
            SwitchRow(
                "Show names and messages",
                supporting = if (previews) null else "Notifications only say “New message”",
                checked = previews,
            ) {
                previews = it
                Push.setShowsPreviews(context, it)
            }
        }
    }
    KitFoot("App lock doesn’t cover notifications. Hide names and messages to keep your chats behind the lock.")
    KitCard {
        KitRow("Keywords", hint = "Words that count as a mention of you in a group", modifier = Modifier.clickable(role = Role.Button, onClick = onKeywords)) { KitChevron() }
    }
    KitFoot(
        "A push carries nothing readable. This phone fetches and decrypts new messages itself. To wake the right phones, " +
            "the server learns who you chat with, and ${if (throughGoogle) "Google's service" else "the push app"} sees only that a message or a call came; " +
            "with notifications off, neither does." +
            if (services == listOf(google)) " Rather not use Google? Install a UnifiedPush app such as ntfy, then choose it here under Delivery." else "",
    )
    if (pickService) {
        PickOne("Delivered by", services, service, { Push.nameOf(context, it) }, onPick = ::use) { pickService = false }
    }
}

/** An explanation that stands apart from the settings around it. */
@Composable
private fun HelperCard(title: String, text: String) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(text, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** Every 1:1 chat, to compare safety numbers with. */
/** Deleting the account asks for the username, so it can't happen by accident. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DeleteAccountPage(username: String, model: AppViewModel, onBack: () -> Unit) {
    var typed by rememberSaveable { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val matches = typed.trim().lowercase() == username

    BackHandler(enabled = !working, onBack = onBack)
    BarPage(bar = { colors ->
        CenterAlignedTopAppBar(
            title = { Text("Delete account", fontWeight = FontWeight.SemiBold) },
            navigationIcon = { RoundBarButton({ if (!working) onBack() }, "Back", Glyphs.Back) },
            colors = colors,
        )
    }) { top ->
        Column(
            Modifier.fillMaxSize().imePadding().verticalScroll(top.scroll).padding(top).padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Glyphs.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.error)
                Spacer(Modifier.width(8.dp))
                Text("This can't be undone", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.error)
            }
            Text(
                "You'll leave every chat and group, your messages on this device are erased, and the username $username becomes free for anyone to take. Your recovery key stops working.",
            )
            OutlinedTextField(
                value = typed,
                onValueChange = { typed = it },
                label = { Text("Type $username to confirm") },
                singleLine = true,
                enabled = !working,
                modifier = Modifier.fillMaxWidth(),
            )
            error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            Button(
                enabled = matches && !working,
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.error,
                    contentColor = MaterialTheme.colorScheme.onError,
                ),
                onClick = {
                    working = true
                    scope.launch {
                        try {
                            // Afterwards the app is back at sign-up and this page is gone.
                            model.deleteAccount()
                        } catch (e: Exception) {
                            error = e.userMessage
                        } finally {
                            working = false
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (working) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = MaterialTheme.colorScheme.onError)
                } else {
                    Text("Delete account")
                }
            }
        }
    }
}

// ---- rows: the design's, shared with the other settings pages ----

@Composable
internal fun SectionHeader(title: String) {
    Text(
        title,
        color = tones().secondary,
        fontSize = 13.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(start = 20.dp, end = 20.dp, top = 18.dp, bottom = 8.dp),
    )
}

@Composable
internal fun Footer(text: String, color: Color = tones().secondary) {
    Text(
        text,
        color = color,
        fontSize = 13.sp,
        lineHeight = 18.5.sp,
        modifier = Modifier.padding(start = 22.dp, end = 22.dp, top = 6.dp, bottom = 4.dp),
    )
}

@Composable
internal fun ValueRow(label: String, value: String, monospace: Boolean = false) {
    KitRow(label) {
        SelectionContainer {
            Text(
                value,
                color = tones().secondary,
                fontSize = if (monospace) 12.sp else 14.5.sp,
                fontFamily = if (monospace) FontFamily.Monospace else null,
                maxLines = 1,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 200.dp),
            )
        }
    }
}

@Composable
internal fun ActionRow(title: String, destructive: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    KitButton(title, color = if (destructive) tones().danger else null, weight = if (destructive) FontWeight.SemiBold else FontWeight.Normal, enabled = enabled, onClick = onClick)
}

@Composable
internal fun SwitchRow(
    title: String,
    checked: Boolean,
    supporting: String? = null,
    enabled: Boolean = true,
    onChange: (Boolean) -> Unit,
) {
    KitRow(
        title,
        hint = supporting,
        modifier = Modifier.toggleable(value = checked, enabled = enabled, role = Role.Switch, onValueChange = onChange),
    ) {
        IosSwitch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

/** A row on You: an icon tile, the page it opens, a line about it, and a value. */
@Composable
private fun CategoryRow(title: String, detail: String, value: String, icon: androidx.compose.ui.graphics.vector.ImageVector, tint: Color, onClick: () -> Unit) {
    val t = tones()
    Row(
        // At least 62 dp, taller when the text is large, so nothing is cut.
        Modifier.fillMaxWidth().heightIn(min = 62.dp).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        IconTile(icon, tint)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Text(title, color = t.text, fontSize = 16.sp, fontWeight = FontWeight.Medium)
            Text(detail, color = t.secondary, fontSize = 12.5.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        }
        if (value.isNotEmpty()) Text(value, color = t.secondary, fontSize = 14.sp)
        KitChevron()
    }
}

/** chevron.forward, faint, at the end of a row that opens a page. */
@Composable
private fun Chevron() {
    Icon(Glyphs.Forward, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f), modifier = Modifier.size(16.dp))
}

/**
 * A run of rows in one rounded card on the grey page, as in iPhone
 * settings, with hairlines between them from [inset] to the edge.
 */
@Composable
internal fun Group(inset: Dp = 0.dp, outer: Dp = 16.dp, radius: Dp = 20.dp, content: @Composable () -> Unit) {
    val lines = remember { mutableListOf<Int>() }
    val hairline = tones().line
    val shape = RoundedCornerShape(radius)
    Layout(
        content = content,
        modifier = Modifier
            .padding(horizontal = outer)
            .fillMaxWidth()
            .clip(shape)
            .background(tones().surface)
            .border(1.dp, Kit.cardLine(), shape)
            .drawWithContent {
                drawContent()
                val start = inset.toPx()
                lines.forEach { y -> drawLine(hairline, Offset(start, y.toFloat()), Offset(size.width, y.toFloat()), strokeWidth = 1.dp.toPx()) }
            },
    ) { measurables, constraints ->
        val placeables = measurables.map { it.measure(constraints.copy(minHeight = 0)) }.filter { it.height > 0 }
        layout(constraints.maxWidth, placeables.sumOf { it.height }) {
            lines.clear()
            var y = 0
            placeables.forEachIndexed { i, p ->
                p.place(0, y)
                y += p.height
                if (i < placeables.lastIndex) lines += y
            }
        }
    }
}
