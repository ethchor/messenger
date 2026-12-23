package com.qwantarc.messenger.ui

import androidx.compose.foundation.layout.PaddingValues
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.ConnectorChoice
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.Connector
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.maxConnectorChats
import com.qwantarc.messenger.core.maxConnectors
import com.qwantarc.messenger.userMessage
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Claude on a computer, among the linked devices: where it's connected,
// letting it in, and changing what it may see (docs/TEAMS.md). The iPhone
// has the same (ConnectorViews.swift).

/** The part of Linked devices about Claude. */
@Composable
internal fun ConnectorsSection(model: AppViewModel, onConnect: () -> Unit, onOpen: (String) -> Unit) {
    var connectors by remember { mutableStateOf<List<Connector>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        // One that was just let in is heard from within seconds, if its
        // computer is on.
        do {
            try {
                connectors = model.connectors()
                error = null
            } catch (e: Exception) {
                error = e.userMessage
            }
            val waiting = connectors.any { !it.connected }
            if (waiting) delay(2_000)
        } while (waiting)
    }
    KitLabel("Claude")
    KitCard(radius = 24.dp) {
        connectors.forEach { connector -> ConnectorRow(connector) { onOpen(connector.id) } }
        KitButton("Connect Claude", weight = FontWeight.SemiBold, enabled = connectors.size < maxConnectors().toInt(), onClick = onConnect)
    }
    KitFoot("Claude on your computer can read the chats you pick for it, and write in them if you let it. What it reads goes to Anthropic, which makes Claude.")
    error?.let { KitFoot(it, color = tones().danger) }
}

@Composable
private fun ConnectorRow(connector: Connector, onClick: () -> Unit) {
    val t = tones()
    val chats = if (connector.chats.size == 1) "1 chat" else "${connector.chats.size} chats"
    val about = when {
        !connector.connected -> "Connecting. Keep Messenger open for a moment."
        connector.maySend -> "$chats · reads and writes"
        else -> "$chats · reads only"
    }
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Box(Modifier.size(44.dp).background(Palette.TileApricot, RoundedCornerShape(14.dp)), contentAlignment = Alignment.Center) {
            Icon(Glyphs.Sparkles, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(20.dp))
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(connector.name, color = t.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
            Text(about, color = t.secondary, fontSize = 13.sp)
        }
        KitChevron()
    }
}

/**
 * Ticking the chats, and the two switches. The same when Claude is let in and
 * when it's changed later. [already] are the chats it may see already.
 */
@Composable
private fun ConnectorChoices(
    state: UiState,
    model: AppViewModel,
    choice: ConnectorChoice,
    already: Set<String> = emptySet(),
    onChange: (ConnectorChoice) -> Unit,
) {
    val t = tones()
    val showToast = LocalShowToast.current
    val most = remember { maxConnectorChats().toInt() }
    var chats by remember { mutableStateOf<List<ConversationSummary>>(emptyList()) }
    var query by remember { mutableStateOf("") }
    LaunchedEffect(already) {
        // Those it has first, then the rest, the latest active first.
        val others = runCatching { model.chatsForConnector() }.getOrDefault(emptyList())
        chats = state.conversations.filter { it.id in already } + others.filter { it.id !in already }
    }
    val q = query.trim().lowercase()
    val shown = chats.filter { state.profiles.isCalled(it, q) }

    KitLabel("Chats Claude may see", trailing = "${choice.chats.size} of $most")
    ComposeSearchField(query, { query = it }, placeholder = "Search chats", outer = 0.dp)
    KitCard(radius = 24.dp) {
        shown.forEach { chat ->
            val on = chat.id in choice.chats
            Row(
                Modifier.fillMaxWidth().clickable(role = Role.Checkbox) {
                    when {
                        on -> onChange(choice.copy(chats = choice.chats - chat.id))
                        choice.chats.size >= most -> showToast("Claude can have up to $most chats")
                        else -> onChange(choice.copy(chats = choice.chats + chat.id))
                    }
                }.semantics { selected = on }.padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Avatar(chat.title, isGroup = chat.kind == ConversationKind.GROUP, size = 40, stamp = true)
                Text(state.profiles.nameOf(chat), fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text, maxLines = 1, modifier = Modifier.weight(1f))
                PickTick(on)
            }
        }
        if (shown.isEmpty()) {
            Box(Modifier.fillMaxWidth().height(54.dp), contentAlignment = Alignment.Center) {
                Text(if (query.isEmpty()) "No chats to pick yet" else "No chat by that name", fontSize = 15.sp, color = t.secondary)
            }
        }
    }
    KitFoot("Locked chats and chats in vanish mode stay out.")
    KitCard(radius = 24.dp) {
        SwitchRow("Let Claude write too", checked = choice.maySend, supporting = "As you, and marked “with Claude”") {
            onChange(choice.copy(maySend = it))
        }
        // A chat just picked could bring its messages from before.
        if (already.isEmpty() || !already.containsAll(choice.chats)) {
            SwitchRow("With the messages from before", checked = choice.withEarlier, supporting = "Otherwise only what’s written from now on") {
                onChange(choice.copy(withEarlier = it))
            }
        }
    }
}

/** After Claude's code was scanned or pasted: what it may see, and Connect. */
@Composable
internal fun ConnectorApproval(code: String, name: String, state: UiState, model: AppViewModel, top: PaddingValues, modifier: Modifier = Modifier, onDone: () -> Unit) {
    val t = tones()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var choice by remember { mutableStateOf(ConnectorChoice()) }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    Column(modifier.fillMaxSize()) {
        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(top).padding(start = 16.dp, end = 16.dp, bottom = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("Connect “$name”?", style = displayStyle(24.sp, bold = true), lineHeight = 28.sp, color = t.text)
            Text(
                "Connect only a computer of your own. Claude sees the chats you pick here and no others, and what it reads there goes to Anthropic, like anything you ask Claude about.",
                fontSize = 15.sp, lineHeight = 21.sp, color = t.secondary,
            )
            ConnectorChoices(state, model, choice) { choice = it }
        }
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            BigButton(if (choice.chats.isEmpty()) "Pick a chat" else "Connect", enabled = choice.chats.isNotEmpty(), working = working) {
                scope.launch {
                    if (!confirmOwner(context, "Let Claude into the chats you picked")) return@launch
                    working = true
                    try {
                        model.approveConnector(code, choice)
                        onDone()
                    } catch (e: Exception) {
                        error = e.userMessage
                    } finally {
                        working = false
                    }
                }
            }
            error?.let { KitFoot(it, color = t.danger) }
        }
    }
}

/** One computer Claude is connected on: what it may see, and ending it. */
@Composable
fun ConnectorPage(id: String, state: UiState, model: AppViewModel, onBack: () -> Unit) {
    val t = tones()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var connector by remember { mutableStateOf<Connector?>(null) }
    var choice by remember { mutableStateOf(ConnectorChoice()) }
    var ending by remember { mutableStateOf(false) }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    BackHandler(onBack = onBack)
    LaunchedEffect(id) {
        try {
            val found = model.connectors().firstOrNull { it.id == id }
            // Ended meanwhile, on another of your devices.
            if (found == null) return@LaunchedEffect onBack()
            choice = ConnectorChoice(found.chats.toSet(), found.maySend)
            connector = found
        } catch (e: Exception) {
            error = e.userMessage
        }
    }

    fun perform(work: suspend () -> Unit) {
        scope.launch {
            working = true
            try {
                work()
                onBack()
            } catch (e: Exception) {
                error = e.userMessage
            } finally {
                working = false
            }
        }
    }

    KitPage("Claude", onBack, back = "Devices") {
        connector?.let { c ->
            val before = remember(c) { c.chats.toSet() }
            val changed = choice.chats != before || choice.maySend != c.maySend
            Text(
                c.name, style = displayStyle(24.sp, bold = true), lineHeight = 28.sp, color = t.text,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
            ConnectorChoices(state, model, choice, already = before) { choice = it }
            BigButton("Save", enabled = changed && choice.chats.isNotEmpty(), working = working, modifier = Modifier.padding(top = 4.dp)) {
                // Asked for only to let Claude see or do more.
                val more = !before.containsAll(choice.chats) || (choice.maySend && !c.maySend)
                scope.launch {
                    if (more && !confirmOwner(context, "Change what Claude may see")) return@launch
                    perform { model.setConnector(c.id, choice) }
                }
            }
            if (choice.chats.isEmpty()) KitFoot("To take every chat away, disconnect it.")
            KitGap()
            KitCard(radius = 24.dp) {
                KitButton("Disconnect", color = t.danger, weight = FontWeight.SemiBold, centred = true, enabled = !working) { ending = true }
            }
        }
        error?.let { KitFoot(it, color = t.danger) }
    }

    if (ending) {
        AlertDialog(
            onDismissRequest = { ending = false },
            title = { Text("Disconnect “${connector?.name.orEmpty()}”?") },
            text = { Text("The chats are erased from that computer once it’s online. What Claude has read already stays in your conversations with Claude.") },
            confirmButton = {
                TextButton(
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        ending = false
                        perform { model.removeConnector(id) }
                    },
                ) { Text("Disconnect") }
            },
            dismissButton = { TextButton(onClick = { ending = false }) { Text("Cancel") } },
        )
    }
}
