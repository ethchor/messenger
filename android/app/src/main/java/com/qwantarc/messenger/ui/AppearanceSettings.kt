package com.qwantarc.messenger.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState

/** You → Chats and appearance: theme, ink and paper, as designed (LookPage on the iPhone). */
@Composable
fun ColumnScope.LookPage(state: UiState, model: AppViewModel) {
    val appearance = LocalAppearance.current
    val avatar = avatarDrawing(state.myProfile?.avatar)
    val t = tones()
    KitLabel("Theme")
    IosSegmented(ThemeChoice.entries.map { it.label }, ThemeChoice.entries.indexOf(appearance.theme), large = true) {
        appearance.changeTheme(ThemeChoice.entries[it])
    }
    KitLabel("Your ink · tints your bubbles, and how others see your avatar")
    Box(Modifier.padding(vertical = 8.dp, horizontal = 2.dp)) {
        InkSwatches(appearance.ink) { model.setProfile(avatar, it) }
    }
    KitLabel("Chat paper")
    ChatPreview(appearance.paper, appearance.ink)
    PaperChips(appearance.paper) { appearance.changePaper(it) }
    Text(
        "Live papers move gently and ripple when a message comes or goes. Pick a different paper for one chat from its details.",
        color = t.secondary,
        fontSize = 13.sp,
        lineHeight = 18.5.sp,
        modifier = Modifier.padding(horizontal = 4.dp),
    )
}

/**
 * You → Profile: the card from You, your avatar, what you say about yourself,
 * and your colour.
 */
@Composable
fun ColumnScope.ProfilePage(state: UiState, model: AppViewModel, onStatus: () -> Unit) {
    val appearance = LocalAppearance.current
    val avatar = avatarDrawing(state.myProfile?.avatar)
    val t = tones()
    val me = state.account?.username ?: ""
    var editing by remember { mutableStateOf(false) }
    MeCard(me, state.online, onEdit = null, onStatus = onStatus)
    AvatarRow(me, editing) { editing = !editing }
    AnimatedVisibility(editing) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { AvatarStylePicker(state, model) }
    }
    AboutYouCard(state, model, onStatus)
    KitPanel(spacing = 12.dp) {
        KitLabelRow("Your colour", appearance.ink.label)
        InkSwatches(appearance.ink) { model.setProfile(avatar, it) }
        Text("Tints your bubbles, and the Q on your card when you tap it. Friends see your avatar in it too.", color = t.secondary, fontSize = 13.sp, lineHeight = 18.sp)
    }
}

@Composable
private fun KitLabelRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth()) {
        Text(label, color = tones().secondary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
        Text(value, color = tones().text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
    }
}

/** Your avatar, and a button that opens the ways to change it below. */
@Composable
private fun AvatarRow(username: String, editing: Boolean, onEdit: () -> Unit) {
    val t = tones()
    KitPanel {
        Row(
            Modifier.fillMaxWidth().clickable(interactionSource = null, indication = null, role = Role.Button, onClick = onEdit),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Avatar(username, size = 64, stamp = true)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Your avatar", color = t.text, fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold)
                Text("How others see you", color = t.secondary, fontSize = 13.5.sp, lineHeight = 18.sp)
            }
            Text(
                if (editing) "Done" else "Edit", color = t.text, fontSize = 14.5.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold,
                modifier = Modifier.border(1.5.dp, t.text, RoundedCornerShape(50)).padding(horizontal = 15.dp, vertical = 7.dp),
            )
        }
    }
}

/** Two bubbles on the paper, in the ink: what a chat will look like. */
@Composable
private fun ChatPreview(paper: Paper, ink: Ink) {
    val t = tones()
    // Chats sit on the dark sheet, so the preview does too.
    androidx.compose.runtime.CompositionLocalProvider(LocalForceDark provides true) {
        val shape = RoundedCornerShape(20.dp)
        Box(
            Modifier.fillMaxWidth().height(150.dp).clip(shape).border(1.dp, t.line, shape)
                .semantics { contentDescription = "Preview of a chat on ${paper.label} paper" },
            contentAlignment = Alignment.BottomCenter,
        ) {
            PaperBackground(paper, ink, Modifier.matchParentSize())
            Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(Modifier.fillMaxWidth()) {
                    Bubble("Kaia at 8:30?", incomingBubble(true), Palette.Cream, outgoing = false)
                    Spacer(Modifier.weight(1f).widthIn(min = 40.dp))
                }
                Row(Modifier.fillMaxWidth()) {
                    Spacer(Modifier.weight(1f).widthIn(min = 40.dp))
                    Bubble("Booked. Window table", ink.bubble(true), ink.onBubble, outgoing = true)
                }
            }
        }
    }
}

@Composable
private fun Bubble(text: String, color: Color, textColor: Color, outgoing: Boolean) {
    val shape = if (outgoing) RoundedCornerShape(16.dp, 16.dp, 5.dp, 16.dp) else RoundedCornerShape(16.dp, 16.dp, 16.dp, 5.dp)
    Text(text, color = textColor, fontSize = 14.sp, modifier = Modifier.background(color, shape).padding(horizontal = 11.dp, vertical = 7.dp))
}

/** One avatar to pick, ringed in the ink when it's yours. */
@Composable
private fun Choice(selected: Boolean, label: String, ink: Ink, onClick: () -> Unit, content: @Composable () -> Unit) {
    val dark = isDark()
    Box(
        Modifier
            .size(56.dp)
            .border(BorderStroke(2.5.dp, if (selected) ink.color(dark) else Color.Transparent), CircleShape)
            .padding(4.dp)
            .clip(CircleShape)
            .clickable(role = Role.RadioButton, onClick = onClick)
            .semantics {
                contentDescription = label
                this.selected = selected
            },
        contentAlignment = Alignment.Center,
    ) {
        content()
    }
}

/** A small sample of a paper, to pick it. */
@Composable
fun PaperTile(paper: Paper, ink: Ink, selected: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val dark = isDark()
    Column(
        modifier
            .clickable(role = Role.RadioButton, onClick = onClick)
            .semantics { this.selected = selected },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Box(
            Modifier
                .fillMaxWidth()
                .height(64.dp)
                .clip(RoundedCornerShape(10.dp))
                .border(
                    BorderStroke(if (selected) 2.dp else 1.dp, if (selected) ink.color(dark) else MaterialTheme.colorScheme.outlineVariant),
                    RoundedCornerShape(10.dp),
                ),
        ) {
            androidx.compose.runtime.CompositionLocalProvider(LocalForceDark provides true) {
                PaperBackground(paper, ink, Modifier.fillMaxSize(), still = true)
            }
        }
        Text(
            paper.label,
            style = MaterialTheme.typography.labelMedium,
            color = if (selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** The paper a chat has: its own, or the one all chats use. */
@Composable
fun shownPaper(conversationId: String): Paper = LocalAppearance.current.run { chatPapers[conversationId] ?: paper }

/** A chat's info → its paper: a strip of the chat on it, and what else there is. */
@Composable
fun ChatPaperChooser(conversationId: String) {
    val appearance = LocalAppearance.current
    val own = appearance.chatPapers[conversationId]
    val shown = shownPaper(conversationId)
    Column(Modifier.padding(vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        androidx.compose.runtime.CompositionLocalProvider(LocalForceDark provides true) {
            Box(Modifier.fillMaxWidth().height(64.dp).clip(RoundedCornerShape(16.dp)).clearAndSetSemantics {}) {
                PaperBackground(shown, appearance.ink, Modifier.matchParentSize(), still = true)
                Row(Modifier.fillMaxSize().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Bubble("Kal milte hain?", incomingBubble(true), Palette.Cream, outgoing = false)
                    Spacer(Modifier.weight(1f))
                    Bubble("Pakka!", appearance.ink.bubble(true), appearance.ink.onBubble, outgoing = true)
                }
            }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            FilterChip("Same as others", selected = own == null) { appearance.changeChatPaper(conversationId, null) }
            Paper.entries.forEach { paper ->
                FilterChip(paper.label, selected = own == paper) { appearance.changeChatPaper(conversationId, paper) }
            }
        }
    }
}


/** Sticker, Photo or Initials: how you appear, with the choices for each (as on the iPhone). */
@Composable
private fun AvatarStylePicker(state: UiState, model: AppViewModel) {
    val appearance = LocalAppearance.current
    val ink = appearance.ink
    val me = state.account?.username ?: ""
    val hasPhoto = state.profilePhotos[me] != null
    val avatar = avatarDrawing(state.myProfile?.avatar)
    val current = if (hasPhoto) 1 else if (avatar != null) 0 else 2
    var chosen by remember { mutableStateOf<Int?>(null) }
    var working by remember { mutableStateOf(false) }
    val shown = chosen ?: current
    val t = tones()
    val dark = isDark()
    IosSegmented(listOf("Sticker", "Photo", "Initials"), shown, Modifier.padding(top = 6.dp)) { chosen = it }
    KitPanel {
        when (shown) {
            0 -> {
                Text("Pick a sticker · ${AvatarDrawing.entries.size} in the app", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = t.secondary)
                // Four to a row, as on the design; the chosen one lifts. All of
                // them, in a box that scrolls.
                Column(Modifier.fillMaxWidth().height(300.dp).verticalScroll(rememberScrollState()).padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                AvatarDrawing.entries.chunked(4).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { drawing ->
                            val index = AvatarDrawing.entries.indexOf(drawing)
                            val on = !hasPhoto && avatar == drawing
                            val shape = RoundedCornerShape(20.dp)
                            val lift by androidx.compose.animation.core.animateDpAsState(
                                if (on) (-3).dp else 0.dp,
                                androidx.compose.animation.core.spring(dampingRatio = 0.55f),
                                label = "lift",
                            )
                            Box(
                                Modifier.weight(1f).aspectRatio(1f).offset(y = lift).clip(shape)
                                    .background(if (on) STICKER_TILES[index % 4] else if (dark) Color(0xFF1F1F23) else Color(0xFFF7F5EE))
                                    .border(if (on) 2.dp else 1.5.dp, if (on) t.text else t.line, shape)
                                    .clickable(role = Role.RadioButton) {
                                        if (hasPhoto) model.setProfilePhoto(null)
                                        model.setProfile(drawing, ink)
                                    }
                                    .semantics { contentDescription = drawing.title; selected = on }
                                    .padding(10.dp),
                            ) { AvatarArt(drawing, Color.Transparent, Modifier.fillMaxSize()) }
                        }
                        repeat(4 - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
                }
            }
            1 -> {
                ProfilePhotoButtons(working) { jpeg -> working = true; model.setProfilePhoto(jpeg) { working = false } }
                if (hasPhoto) {
                    Text(
                        "Remove photo", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = t.danger,
                        modifier = Modifier.clickable { working = true; model.setProfilePhoto(null) { working = false; chosen = 0 } }.padding(vertical = 6.dp),
                    )
                }
                Text("Your photo is encrypted like a message. Where and when it was taken is stripped before it leaves your phone.", fontSize = 13.sp, lineHeight = 18.sp, color = t.secondary)
            }
            else -> {
                Text("Your initial on a stamp in your colour. Clean, and always readable.", fontSize = 13.5.sp, lineHeight = 18.sp, color = t.secondary)
                if (current != 2) MarigoldButton("Use my initial") {
                    if (hasPhoto) model.setProfilePhoto(null)
                    model.setProfile(null, ink)
                }
            }
        }
    }
}

/** The tile behind a chosen sticker, as on the design: four colours in turn. */
private val STICKER_TILES = listOf(Color(0xFFFFD23F), Color(0xFFF4A6D0), Color(0xFFC3B5FF), Color(0xFF5DC584))
