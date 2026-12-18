package com.qwantarc.messenger.ui

import android.content.Context
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.Invite
import com.qwantarc.messenger.userMessage
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date

/** You → Invite someone: a code for a friend to sign up with, on a server that lets people in by invitation. */
@Composable
fun InvitePage(state: UiState, model: AppViewModel, onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    var invite by remember { mutableStateOf<Invite?>(null) }
    // Whether the server asks for codes; null until it says.
    var inviteOnly by remember { mutableStateOf<Boolean?>(null) }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { inviteOnly = runCatching { model.serverInviteOnly() }.getOrNull() }
    BackHandler(onBack = onBack)

    val t = tones()
    val server = state.account?.serverUrl ?: state.serverUrl
    KitPage("Invite someone", onBack) {
        if (inviteOnly == false) {
            KitFoot("Anyone can sign up on ${hostOf(server)}, so nobody needs a code here: tell them to download Messenger and use that server.")
        }
        KitCard(radius = 24.dp) {
            Column(
                Modifier.fillMaxWidth().padding(vertical = 22.dp, horizontal = 14.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val shown = invite?.code ?: "XXXX-XXXX-XXXX-XXXX"
                SelectionContainer {
                    Text(
                        shown,
                        fontSize = 24.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace,
                        color = if (invite == null) t.secondary else t.text,
                        textAlign = TextAlign.Center,
                        maxLines = 1,
                        modifier = Modifier.semantics { contentDescription = invite?.let { "Invite code ${it.code}" } ?: "No code yet" },
                    )
                }
                invite?.let { Text(expiry(it), fontSize = 13.sp, color = t.secondary) }
            }
            invite?.let { current ->
                KitButton("Copy") {
                    clipboard.setText(AnnotatedString(current.code))
                    model.showToast("Copied")
                }
                KitButton("Share") { shareInvite(context, server, current, me = null) }
            }
            KitButton(if (invite == null) "Make a code" else "Make another", weight = FontWeight.SemiBold, enabled = !working) {
                scope.launch {
                    working = true
                    try {
                        invite = model.createInvite()
                        error = null
                    } catch (e: Exception) {
                        error = e.userMessage
                    } finally {
                        working = false
                    }
                }
            }
        }
        if (working) {
            Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
            }
        }
        error?.let { KitFoot(it, color = t.danger) }
        KitFoot("A code works once, for a week. Whoever has it can sign up, so send it only to the person it's for. You can have ten waiting at a time.")
    }
}

private fun hostOf(server: String): String = runCatching { java.net.URI(server).host }.getOrNull() ?: server

private fun expiry(invite: Invite): String {
    val until = DateFormat.getDateInstance(DateFormat.LONG).format(Date(invite.expiresAtMs.toLong()))
    return "Works once, until $until"
}

/** Shares an invite code, with the server it's for, through whatever app the person picks. */
fun shareInvite(context: Context, server: String, invite: Invite, me: String?) {
    val text = buildString {
        append("Join me on Messenger. Server: $server. Invite code: ${invite.code} (it works once, for a week).")
        if (me != null) append(" Then find me as @$me.")
    }
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_TEXT, text)
    }
    context.startActivity(Intent.createChooser(send, null))
}
