package com.qwantarc.messenger.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.ReportReason
import com.qwantarc.messenger.core.reportChoices
import kotlinx.coroutines.launch

/** Whom a report is about and, when it starts from one of their messages, which. */
class ReportTarget(val username: String, val conversationId: String? = null, val message: MessageView? = null)

/** Opens a report about someone. Null where nobody takes them: no Report button then. */
val LocalReport = compositionLocalOf<((ReportTarget) -> Unit)?> { null }

/**
 * Reporting someone: why, what happened, whether what they wrote goes along,
 * and whether to block them too. It goes, encrypted, to whoever looks after
 * the server. The iPhone has the same (ReportSheet.swift).
 */
@Composable
fun ReportSheet(target: ReportTarget, state: UiState, model: AppViewModel, onDismiss: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    val name = state.profiles.nameOf(target.username)
    val choices = remember { reportChoices() }
    var reason by remember { mutableStateOf<ReportReason?>(null) }
    var note by remember { mutableStateOf("") }
    var wordsToo by remember { mutableStateOf(true) }
    var blockToo by remember { mutableStateOf(true) }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val blocked by produceState(false) { value = target.username in model.blockedUsers() }
    val hasWords = target.message?.text?.isNotEmpty() == true

    ScreenDialog({ if (!working) onDismiss() }) {
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f)).statusBarsPadding()
                .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }, enabled = !working, onClick = onDismiss),
        ) {
            Column(
                Modifier.align(Alignment.BottomCenter).fillMaxWidth().clip(RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)).background(t.home)
                    .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }) {}
                    .navigationBarsPadding().imePadding().padding(top = 10.dp, bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(Modifier.align(Alignment.CenterHorizontally).size(40.dp, 5.dp).clip(CircleShape).background(t.line))
                Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Report $name", style = displayStyle(22.sp), color = t.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    Text(
                        "Cancel", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = t.secondary,
                        modifier = Modifier.clip(CircleShape).clickable(enabled = !working, role = Role.Button, onClick = onDismiss).padding(horizontal = 12.dp, vertical = 8.dp),
                    )
                }
                Column(
                    Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    target.message?.let { message ->
                        val shape = RoundedCornerShape(18.dp)
                        Row(
                            Modifier.fillMaxWidth().height(IntrinsicSize.Min).clip(shape).background(t.surface)
                                .border(1.dp, Kit.cardLine(), shape).padding(horizontal = 12.dp, vertical = 10.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Box(Modifier.width(4.dp).fillMaxHeight().clip(RoundedCornerShape(2.dp)).background(Palette.TilePink))
                            Text(
                                if (hasWords) message.textInShort else "Photos, videos or files",
                                fontSize = 14.sp, lineHeight = 19.sp, color = t.secondary, maxLines = 3, overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    KitCard(radius = 24.dp) {
                        choices.forEach { choice ->
                            val on = reason == choice.reason
                            KitRow(
                                choice.label,
                                modifier = Modifier.clickable(enabled = !working, role = Role.RadioButton) { reason = choice.reason }.semantics { selected = on },
                            ) { PickTick(on) }
                        }
                    }
                    KitPanel {
                        Box {
                            if (note.isEmpty()) Text("What happened? (optional)", fontSize = 16.sp, color = t.secondary)
                            BasicTextField(
                                value = note,
                                onValueChange = { note = it.take(MOST) },
                                enabled = !working,
                                minLines = 2,
                                textStyle = TextStyle(fontFamily = TextFont, fontSize = 16.sp, lineHeight = 22.sp, color = t.text),
                                cursorBrush = SolidColor(t.text),
                                modifier = Modifier.fillMaxWidth().heightIn(max = 140.dp).semantics { contentDescription = "What happened" },
                            )
                        }
                    }
                    if (hasWords || !blocked) {
                        KitCard(radius = 24.dp) {
                            if (hasWords) KitRow("Send this message along", hint = "So it’s clear what this is about") { IosSwitch(wordsToo, { wordsToo = it }) }
                            if (!blocked) KitRow("Block $name too", hint = "They can’t write to you any more") { IosSwitch(blockToo, { blockToo = it }) }
                        }
                    }
                    KitFoot(
                        "It goes encrypted to @${state.reportsTo}, who looks after this server: whom it’s about, why, and what you add here. " +
                            "Nothing else from your chats goes along, and no photos. $name isn’t told.",
                    )
                    error?.let { KitFoot(it, color = t.danger) }
                }
                Box(Modifier.padding(horizontal = 16.dp)) {
                    BigButton("Send report", enabled = reason != null, working = working) {
                        val why = reason ?: return@BigButton
                        working = true
                        error = null
                        scope.launch {
                            error = model.report(target, why, note, wordsToo || !hasWords, blockToo && !blocked)
                            working = false
                            if (error == null) onDismiss()
                        }
                    }
                }
            }
        }
    }
}

private const val MOST = 1000
