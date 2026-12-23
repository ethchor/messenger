package com.qwantarc.messenger.ui

import com.qwantarc.messenger.core.mutedForever
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.draw.clip
import androidx.compose.ui.Alignment
import androidx.compose.material3.Icon
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.clickable
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.NotificationLevel

/** The chat actions that need a second tap to confirm. */
sealed class ChatConfirm(val conversation: ConversationSummary) {
    class Block(c: ConversationSummary) : ChatConfirm(c)
    class Clear(c: ConversationSummary) : ChatConfirm(c)
    class Delete(c: ConversationSummary) : ChatConfirm(c)
    class ExitGroup(c: ConversationSummary) : ChatConfirm(c)

    fun title(profiles: Profiles): String =
        when (this) {
            is Block -> "Block ${profiles.nameOf(conversation)}?"
            is Clear -> "Clear this chat?"
            is Delete -> if (conversation.kind == ConversationKind.GROUP) "Delete this group?" else "Delete this chat?"
            is ExitGroup -> "Exit ${conversation.title}?"
        }

    val message: String
        get() = when (this) {
            is Block -> "Their messages won't reach this phone, here or in groups, and you can't message them. They aren't told."
            is Clear -> "Its messages, photos and files are deleted from this phone. The chat stays, and the others keep their copies."
            is Delete -> when {
                !conversation.active -> "It's deleted from this phone, with its messages and files."
                conversation.kind == ConversationKind.GROUP -> "You'll leave the group, and it's deleted from this phone."
                else -> "The chat ends for both of you, and it's deleted from this phone."
            }
            is ExitGroup -> "You'll stop getting its messages. What's already here stays."
        }

    val button: String
        get() = when (this) {
            is Block -> "Block"
            is Clear -> "Clear chat"
            is Delete -> "Delete"
            is ExitGroup -> "Exit group"
        }
}

/** Asks before blocking, clearing, deleting or exiting, then does it. */
@Composable
fun ChatConfirmDialog(confirm: ChatConfirm, model: AppViewModel, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(confirm.title(LocalProfiles.current)) },
        text = { Text(confirm.message) },
        confirmButton = {
            TextButton(onClick = {
                val c = confirm.conversation
                when (confirm) {
                    is ChatConfirm.Block -> model.setBlocked(c.title, true)
                    is ChatConfirm.Clear -> model.clearChat(c.id)
                    is ChatConfirm.Delete -> model.deleteChat(c.id)
                    is ChatConfirm.ExitGroup -> model.exitGroup(c.id)
                }
                onDismiss()
            }) { Text(confirm.button, color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/**
 * Holding a chat, as designed (and as on the iPhone, ChatActionsSheet): a
 * sheet with the chat's stamp, name and status, then three cards. Mute opens
 * its choices in place, the red ones ask first, in the sheet, and a pinned
 * chat's icon and colour are picked there too. [live]: someone in it shares
 * where they are, which its card shows.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class, androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun ChatActionsMenu(
    conversation: ConversationSummary,
    expanded: Boolean,
    live: Boolean,
    model: AppViewModel,
    @Suppress("UNUSED_PARAMETER") onConfirm: (ChatConfirm) -> Unit,
    onDismiss: () -> Unit,
) {
    if (!expanded) return
    val t = tones()
    val profiles = LocalProfiles.current
    val name = profiles.nameOf(conversation)
    var muteOpen by remember { mutableStateOf(false) }
    var levelOpen by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf<ChatConfirm?>(null) }
    var iconsOpen by remember { mutableStateOf(false) }
    var emojiOpen by remember { mutableStateOf(false) }
    val id = conversation.id
    val unread = conversation.unread > 0u || conversation.markedUnread
    fun act(work: () -> Unit) {
        onDismiss()
        work()
    }
    if (emojiOpen) EmojiPickerSheet(onPick = { emoji -> model.setIcon(id, emoji) }, onDismiss = { emojiOpen = false })
    val automatic = automaticCardColour(conversation, profiles)
    val cardColour = CardColour.of(conversation.cardColour)
    // Material's sheet: it keeps clear of the navigation bar and scrolls
    // when the text is large.
    androidx.compose.material3.ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = androidx.compose.material3.rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp),
        containerColor = t.home,
        dragHandle = null,
    ) {
            Column(
                Modifier.fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .navigationBarsPadding()
                    .padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                androidx.compose.foundation.layout.Box(Modifier.align(Alignment.CenterHorizontally).size(38.dp, 5.dp).clip(CircleShape).background(t.line))
                if (iconsOpen && confirm == null) CardPreview(conversation, name, cardIcon(conversation, live), cardColour?.color ?: automatic)
                else Row(Modifier.padding(start = 4.dp, end = 4.dp, top = 2.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Avatar(conversation.title, isGroup = conversation.kind == ConversationKind.GROUP, size = 52, stamp = true)
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(name, style = displayStyle(21.sp), color = t.text, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                        Text(
                            if (conversation.kind == ConversationKind.GROUP) "Group · ${conversation.memberCount} members" else "@${conversation.title}",
                            fontSize = 13.5.sp, color = t.secondary, maxLines = 1,
                        )
                    }
                }
                val c = confirm
                if (c != null) {
                    Column(Modifier.padding(horizontal = 4.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(c.title(profiles), style = displayStyle(24.sp), color = t.text)
                        Text(c.message, fontSize = 15.sp, lineHeight = 22.sp, color = t.secondary)
                        Row(Modifier.padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            androidx.compose.foundation.layout.Box(
                                Modifier.weight(1f).height(54.dp).clip(CircleShape).border(1.5.dp, t.text, CircleShape).clickable { confirm = null },
                                contentAlignment = Alignment.Center,
                            ) { Text("Cancel", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = t.text) }
                            androidx.compose.foundation.layout.Box(
                                Modifier.weight(1f).height(54.dp).clip(CircleShape).background(androidx.compose.ui.graphics.Color(0xFFD92D20)).clickable {
                                    act {
                                        when (c) {
                                            is ChatConfirm.Block -> model.setBlocked(c.conversation.title, true)
                                            is ChatConfirm.Clear -> model.clearChat(c.conversation.id)
                                            is ChatConfirm.Delete -> model.deleteChat(c.conversation.id)
                                            is ChatConfirm.ExitGroup -> model.exitGroup(c.conversation.id)
                                        }
                                    }
                                },
                                contentAlignment = Alignment.Center,
                            ) { Text(c.button, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = androidx.compose.ui.graphics.Color.White) }
                        }
                    }
                } else if (iconsOpen) {
                    // The sheet stays open: icon and colour go together, and the card is up there to see.
                    ColourPicker(cardColour, automatic) { model.setCardColour(id, it?.id) }
                    IconPicker(CardIcon.of(conversation.icon), onEmoji = { emojiOpen = true }) { model.setIcon(id, it) }
                } else {
                    KitCard(radius = 22.dp) {
                        ActionRow(if (unread) "Mark as read" else "Mark as unread", Glyphs.Envelope) { act { model.setRead(id, unread) } }
                        if (!conversation.archived) {
                            ActionRow(if (conversation.pinned) "Unpin" else "Pin", Glyphs.Pin) { act { model.setPinned(id, !conversation.pinned) } }
                        }
                        if (conversation.pinned && !conversation.archived) {
                            ActionRow("Icon and colour", Glyphs.Sparkles, drawn = cardIcon(conversation, live), on = cardColour?.color ?: automatic) { iconsOpen = true }
                        }
                        ActionRow(if (conversation.archived) "Unarchive" else "Archive", Glyphs.Archive) { act { model.setArchived(id, !conversation.archived) } }
                    }
                    KitCard(radius = 22.dp) {
                        Column {
                            ActionRow(
                                if (conversation.mutedUntilMs == null) "Mute" else "Muted", Glyphs.BellSlash,
                                value = when (conversation.mutedUntilMs) { null -> "Off"; mutedForever() -> "Always"; else -> "On" },
                            ) { muteOpen = !muteOpen }
                            androidx.compose.animation.AnimatedVisibility(muteOpen) {
                                androidx.compose.foundation.layout.FlowRow(
                                    Modifier.padding(start = 54.dp, end = 14.dp, bottom = 12.dp),
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    verticalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    MuteChip("Off", conversation.mutedUntilMs == null) { act { model.unmute(id) } }
                                    MuteChip("8 hours", false) { act { model.mute(id, 8 * HOUR) } }
                                    MuteChip("1 week", false) { act { model.mute(id, 7 * 24 * HOUR) } }
                                    MuteChip("Always", conversation.mutedUntilMs == mutedForever()) { act { model.mute(id, null) } }
                                }
                            }
                        }
                        if (conversation.kind == ConversationKind.GROUP) {
                            Column {
                                ActionRow(
                                    "Notify me about", Glyphs.Bell,
                                    value = if (conversation.level == NotificationLevel.ALL) "All" else "Mentions",
                                ) { levelOpen = !levelOpen }
                                androidx.compose.animation.AnimatedVisibility(levelOpen) {
                                    androidx.compose.foundation.layout.FlowRow(
                                        Modifier.padding(start = 54.dp, end = 14.dp, bottom = 12.dp),
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        NotificationLevel.entries.forEach { level ->
                                            MuteChip(level.title, conversation.level == level) { act { model.setLevel(id, level) } }
                                        }
                                    }
                                }
                            }
                        }
                        ActionRow(if (conversation.locked) "Unlock chat" else "Lock chat", Glyphs.Lock) { act { model.setLocked(id, !conversation.locked) } }
                    }
                    KitCard(radius = 22.dp) {
                        if (conversation.kind == ConversationKind.GROUP) {
                            if (conversation.active && !conversation.leaving) {
                                ActionRow("Exit group", Glyphs.Exit, danger = true) { confirm = ChatConfirm.ExitGroup(conversation) }
                            }
                        } else if (conversation.blocked) {
                            ActionRow("Unblock $name", Glyphs.Hand) { act { model.setBlocked(conversation.title, false) } }
                        } else {
                            ActionRow("Block $name", Glyphs.Hand, danger = true) { confirm = ChatConfirm.Block(conversation) }
                        }
                        ActionRow("Clear chat", Glyphs.Eraser, danger = true) { confirm = ChatConfirm.Clear(conversation) }
                        ActionRow("Delete chat", Glyphs.Trash, danger = true) { confirm = ChatConfirm.Delete(conversation) }
                    }
                }
            }
    }
}

@Composable
internal fun ActionRow(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    value: String = "",
    danger: Boolean = false,
    detail: String? = null,
    drawn: CardIcon? = null,
    on: androidx.compose.ui.graphics.Color? = null,
    checked: Boolean = false,
    onClick: () -> Unit,
) {
    val t = tones()
    val color = if (danger) t.danger else t.text
    Row(
        Modifier.fillMaxWidth().heightIn(min = 54.dp).clickable(role = androidx.compose.ui.semantics.Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = if (detail == null) 0.dp else 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(20.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(label, fontSize = 16.sp, fontWeight = FontWeight.Medium, color = color)
            if (detail != null) Text(detail, fontSize = 13.sp, lineHeight = 17.sp, color = t.secondary)
        }
        if (value.isNotEmpty()) Text(value, fontSize = 14.sp, color = t.secondary)
        if (drawn != null) {
            if (on == null) CardSticker(drawn, size = 28.dp, still = true)
            else CardSticker(drawn, Modifier.background(on, RoundedCornerShape(11.dp)).padding(5.dp), size = 24.dp, still = true)
        }
        if (checked) Icon(Glyphs.Checked, contentDescription = "Chosen", tint = t.text, modifier = Modifier.size(18.dp))
    }
}

@Composable
private fun MuteChip(label: String, on: Boolean, onClick: () -> Unit) {
    val t = tones()
    Text(
        label, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold, color = if (on) t.home else t.text,
        modifier = Modifier.height(34.dp).clip(CircleShape).background(if (on) t.text else androidx.compose.ui.graphics.Color.Transparent)
            .border(1.5.dp, if (on) t.text else t.line, CircleShape).clickable(onClick = onClick).padding(horizontal = 13.dp, vertical = 7.dp),
    )
}

const val HOUR = 3_600_000L

/** A pinned chat's card, laid flat, over what's picked for it. */
@Composable
private fun CardPreview(chat: ConversationSummary, name: String, icon: CardIcon, colour: androidx.compose.ui.graphics.Color) {
    val shown by androidx.compose.animation.animateColorAsState(colour, androidx.compose.animation.core.tween(200), label = "card")
    val group = chat.kind == ConversationKind.GROUP
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(26.dp)).background(shown).padding(14.dp).semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        androidx.compose.foundation.layout.Box(Modifier.border(1.5.dp, Palette.Ink, RoundedCornerShape(17.dp))) {
            Avatar(chat.title, isGroup = group, size = 52, stamp = true)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(name, style = displayStyle(21.sp), color = Palette.Ink, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
            Text(if (group) "Group · ${chat.memberCount} members" else "@${chat.title}", fontSize = 13.5.sp, color = Palette.Ink.copy(alpha = 0.82f), maxLines = 1)
        }
        androidx.compose.runtime.key(icon) { CardSticker(icon, size = 52.dp) }
    }
}

/** The colours for a pinned chat's card, the app's own choice first. */
@Composable
private fun ColourPicker(picked: CardColour?, automatic: androidx.compose.ui.graphics.Color, onPick: (CardColour?) -> Unit) {
    val t = tones()
    KitCard(radius = 22.dp) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            (listOf<CardColour?>(null) + CardColour.entries).chunked(6).forEach { line ->
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    line.forEach { colour ->
                        val on = picked == colour
                        androidx.compose.foundation.layout.Box(
                            Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(15.dp))
                                .clickable(role = androidx.compose.ui.semantics.Role.Button) { onPick(colour) }
                                .semantics(mergeDescendants = true) { contentDescription = colour?.name ?: "Automatic colour"; selected = on },
                            contentAlignment = Alignment.Center,
                        ) {
                            androidx.compose.foundation.layout.Box(
                                Modifier.size(44.dp).border(2.dp, if (on) t.text else androidx.compose.ui.graphics.Color.Transparent, CircleShape)
                                    .padding(5.dp).background(colour?.color ?: automatic, CircleShape),
                                contentAlignment = Alignment.Center,
                            ) {
                                if (colour == null) Icon(Glyphs.Sparkles, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(17.dp))
                            }
                        }
                    }
                }
            }
        }
    }
}

/** The drawings to pick from for a pinned chat's card, then any emoji. */
@Composable
private fun IconPicker(picked: CardIcon?, onEmoji: () -> Unit, onPick: (String?) -> Unit) {
    val t = tones()
    KitCard(radius = 22.dp) {
        ActionRow("Automatic", Glyphs.Sparkles, detail = "Shows how the chat is doing: unread, muted, live", checked = picked == null) { onPick(null) }
    }
    KitCard(radius = 22.dp) {
        Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            ShapeKind.picks.chunked(6).forEach { line ->
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    line.forEach { kind ->
                        val on = picked == CardIcon.Drawing(kind)
                        val shape = RoundedCornerShape(15.dp)
                        androidx.compose.foundation.layout.Box(
                            Modifier.weight(1f).height(52.dp).clip(shape)
                                .background(if (on) Palette.Marigold.copy(alpha = 0.28f) else androidx.compose.ui.graphics.Color.Transparent)
                                .border(1.5.dp, if (on) t.text else androidx.compose.ui.graphics.Color.Transparent, shape)
                                .clickable(role = androidx.compose.ui.semantics.Role.Button) { onPick(kind.id) }
                                .semantics(mergeDescendants = true) { contentDescription = kind.title; selected = on },
                            contentAlignment = Alignment.Center,
                        ) {
                            // Only the picked one moves.
                            CardSticker(CardIcon.Drawing(kind), size = 38.dp, still = !on)
                        }
                    }
                    repeat(6 - line.size) { androidx.compose.foundation.layout.Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
    KitCard(radius = 22.dp) {
        ActionRow("Any emoji", Glyphs.Smile, drawn = picked as? CardIcon.Emoji, onClick = onEmoji)
    }
}
