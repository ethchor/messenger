package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.GroupPicture
import com.qwantarc.messenger.core.NewGroupPicture
import com.qwantarc.messenger.media.MediaFiles
import kotlinx.coroutines.launch

// A group's picture, the same to everyone in it: one of the avatars, one of
// the small drawings or any emoji, or a photo, on the group's colour. It's
// tried out on a page of its own, and only sent when someone saves it. As on
// the iPhone (GroupPicture.swift).

/** What a group shows for a face. */
sealed interface GroupFace {
    data object Initials : GroupFace
    data class Avatar(val drawing: AvatarDrawing) : GroupFace
    data class Icon(val icon: CardIcon) : GroupFace

    /** A JPEG on this phone. */
    data class Photo(val path: String) : GroupFace

    /** As the core takes it. */
    fun forCore(): NewGroupPicture = when (this) {
        Initials -> NewGroupPicture.Initials
        is Avatar -> NewGroupPicture.Avatar(drawing.id)
        is Icon -> NewGroupPicture.Icon(
            when (icon) {
                is CardIcon.Drawing -> icon.kind.id
                is CardIcon.Emoji -> icon.emoji
            },
        )
        is Photo -> NewGroupPicture.Photo(path)
    }
}

/** [colour] is null for a group from before colours. */
data class GroupLook(val colour: GroupColour?, val face: GroupFace = GroupFace.Initials)

/** The photos of our groups on this phone, by their id. */
val LocalGroupPhotos = compositionLocalOf<Map<String, String>> { emptyMap() }

/**
 * A group's look, with its [photos]: initials while one isn't here yet, and
 * for a drawing from a newer version of the app.
 */
fun ConversationSummary.look(photos: Map<String, String>): GroupLook {
    val face = when (val it = picture) {
        is GroupPicture.Avatar -> avatarDrawing(it.name)?.let(GroupFace::Avatar)
        is GroupPicture.Icon -> CardIcon.of(it.name)?.let(GroupFace::Icon)
        is GroupPicture.Photo -> photos[it.id]?.let(GroupFace::Photo)
        null -> null
    }
    return GroupLook(groupColour, face ?: GroupFace.Initials)
}

/** A chat's avatar: the group's picture, or that of the person it's with. */
@Composable
fun ChatAvatar(chat: ConversationSummary, size: Int = 44, stamp: Boolean = false) {
    if (chat.kind == ConversationKind.GROUP) GroupStamp(chat.title, chat.look(LocalGroupPhotos.current), size, stamp)
    else Avatar(chat.title, size, stamp)
}

/** A group's stamp: its picture, or its initials, on its colour's tint. [moves]: a drawing does, as on a pinned chat's card. */
@Composable
fun GroupStamp(title: String, look: GroupLook, size: Int, stamp: Boolean = true, moves: Boolean = false) {
    val shape = if (stamp) RoundedCornerShape((size / 3f).dp) else CircleShape
    val ink = inkFor(title, LocalProfiles.current)
    val tint by animateColorAsState(look.colour?.tint ?: ink.pastel, tween(200), label = "tint")
    val photo = (look.face as? GroupFace.Photo)?.let { ProfilePhotoCache.bitmap(it.path) }
    Box(
        Modifier.size(size.dp).clip(shape).background(tint)
            .then(if (stamp) Modifier.border(1.5.dp, tones().stampLine, shape) else Modifier)
            .clearAndSetSemantics {},
        contentAlignment = Alignment.Center,
    ) {
        when (val face = look.face) {
            is GroupFace.Avatar -> AvatarArt(face.drawing, Color.Transparent, Modifier.fillMaxSize(), stamp = stamp)
            is GroupFace.Icon -> key(face.icon) { CardSticker(face.icon, size = (size * 0.62f).dp, still = !moves) }
            is GroupFace.Photo, GroupFace.Initials ->
                if (photo != null) Image(photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                else Text(groupInitials(title), style = displayStyle((size * 0.36f).sp, bold = true), color = look.colour?.deep ?: ink.color(isDark()), maxLines = 1)
        }
    }
}

/** The same, big and lifted off the page. [editable]: a pencil at its corner says a tap changes it. */
@Composable
fun GroupTile(title: String, look: GroupLook, size: Int, modifier: Modifier = Modifier, editable: Boolean = false, label: String, onClick: () -> Unit) {
    val shape = RoundedCornerShape((size / 3f).dp)
    val source = remember { MutableInteractionSource() }
    Box(
        modifier.pressScale(source).clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = label },
    ) {
        Box(Modifier.padding(top = (size * 0.07f).dp).size(size.dp).background(Palette.Ink, shape))
        Box(Modifier.border(2.dp, Palette.Ink, shape)) { GroupStamp(title, look, size, moves = true) }
        if (editable) {
            Box(
                Modifier.align(Alignment.BottomEnd).offset(x = 9.dp, y = 2.dp).size(34.dp).clip(CircleShape).background(Palette.Ink)
                    .border(2.dp, Color.White, CircleShape),
                contentAlignment = Alignment.Center,
            ) { Icon(Glyphs.Pencil, contentDescription = null, tint = Palette.Cream, modifier = Modifier.size(15.dp)) }
        }
    }
}

/** A group's picture full size. */
@Composable
fun GroupPictureViewer(title: String, look: GroupLook, onDismiss: () -> Unit) {
    AvatarViewer(title, (look.face as? GroupFace.Photo)?.path, onDismiss) { side ->
        GroupStamp(title, look, side.value.toInt(), moves = true)
    }
}

private enum class PictureKind(val title: String) { Avatars("Avatars"), Icons("Icons"), Photo("Photo"), Initials("Initials") }

/**
 * Picking a group's picture and colour, with a preview. [save] gets what was
 * picked, and whether the picture is another one or only the colour is. It
 * returns what went wrong, if anything did.
 */
@Composable
fun GroupPicturePage(title: String, now: GroupLook, onDismiss: () -> Unit, save: suspend (GroupLook, newFace: Boolean) -> String?) {
    val t = tones()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // How it looked when the page opened: its photo may still come in.
    val before = remember { now }
    var look by remember { mutableStateOf(now) }
    var kind by remember {
        mutableStateOf(
            when (now.face) {
                is GroupFace.Avatar, GroupFace.Initials -> PictureKind.Avatars
                is GroupFace.Icon -> PictureKind.Icons
                is GroupFace.Photo -> PictureKind.Photo
            },
        )
    }
    var saving by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var emojiOpen by remember { mutableStateOf(false) }
    var viewing by remember { mutableStateOf(false) }

    fun pick(face: GroupFace) {
        if (!saving) look = look.copy(face = face)
    }

    FullScreen(onDismiss) {
        BackHandler(onBack = onDismiss)
        HeaderPage(header = {
            ScreenHeader("Group picture", onDismiss) {
                PillButton("Save", enabled = look != before, working = saving) {
                    saving = true
                    scope.launch {
                        problem = save(look, look.face != before.face)
                        saving = false
                        if (problem == null) onDismiss()
                    }
                }
            }
        }) { top ->
            HomeGround(Modifier.matchParentSize())
            Column(
                Modifier.fillMaxSize().verticalScroll(top.scroll).padding(top).padding(start = 16.dp, end = 16.dp, bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                // As on the group's own page. A tap shows it full size.
                val card by animateColorAsState((look.colour ?: GroupColour.Green).card, tween(200), label = "card")
                Column(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(30.dp)).background(card).dotTexture()
                        .padding(start = 18.dp, end = 18.dp, top = 24.dp, bottom = 16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    GroupTile(title, look, 128, label = "Show the picture full size") { viewing = true }
                    Text(title, style = displayStyle(24.sp), color = Palette.Ink, textAlign = TextAlign.Center)
                }
                problem?.let { Text(it, fontSize = 13.5.sp, color = t.danger, modifier = Modifier.padding(horizontal = 6.dp)) }
                KitCard(radius = 22.dp) {
                    Row(Modifier.padding(10.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        GroupColour.entries.forEach { colour ->
                            val on = look.colour == colour
                            Box(
                                Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(15.dp))
                                    .clickable(role = Role.RadioButton) { if (!saving) look = look.copy(colour = colour) }
                                    .semantics(mergeDescendants = true) { contentDescription = colour.label; selected = on },
                                contentAlignment = Alignment.Center,
                            ) {
                                Box(Modifier.size(44.dp).border(2.dp, if (on) t.text else Color.Transparent, CircleShape).padding(5.dp).background(colour.card, CircleShape))
                            }
                        }
                    }
                }
                IosSegmented(PictureKind.entries.map { it.title }, kind.ordinal) { kind = PictureKind.entries[it] }
                when (kind) {
                    PictureKind.Avatars -> KitPanel { AvatarGrid((look.face as? GroupFace.Avatar)?.drawing) { pick(GroupFace.Avatar(it)) } }
                    PictureKind.Icons -> {
                        val picked = (look.face as? GroupFace.Icon)?.icon
                        KitCard(radius = 22.dp) { IconGrid(picked) { pick(GroupFace.Icon(CardIcon.Drawing(it))) } }
                        KitCard(radius = 22.dp) {
                            ActionRow("Any emoji", Glyphs.Smile, drawn = picked as? CardIcon.Emoji) { emojiOpen = true }
                        }
                    }
                    PictureKind.Photo -> KitPanel {
                        ProfilePhotoButtons(working = saving) { jpeg ->
                            val file = MediaFiles.newOutgoingFile(context, "jpg")
                            if (runCatching { file.writeBytes(jpeg) }.isSuccess) pick(GroupFace.Photo(file.path))
                        }
                        Text("The photo is encrypted like a message. Where and when it was taken is stripped before it leaves your phone.", fontSize = 13.sp, lineHeight = 18.sp, color = t.secondary)
                    }
                    PictureKind.Initials -> KitPanel {
                        Text("The first letters of its name, on its colour.", fontSize = 13.sp, lineHeight = 18.sp, color = t.secondary)
                        if (look.face != GroupFace.Initials) MarigoldButton("Use its initials") { pick(GroupFace.Initials) }
                    }
                }
                KitFoot("Everyone in the group sees it, sealed like your messages. Anyone in it can change it.")
            }
        }
        if (emojiOpen) EmojiPickerSheet(onPick = { pick(GroupFace.Icon(CardIcon.Emoji(it))) }, onDismiss = { emojiOpen = false })
        if (viewing) GroupPictureViewer(title, look) { viewing = false }
    }
}

/** The avatars, four to a row, in a box that scrolls. The picked one lifts. */
@Composable
fun AvatarGrid(picked: AvatarDrawing?, onPick: (AvatarDrawing) -> Unit) {
    val t = tones()
    val dark = isDark()
    Column(
        Modifier.fillMaxWidth().height(300.dp).verticalScroll(rememberScrollState()).padding(top = 4.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        AvatarDrawing.entries.chunked(4).forEach { row ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { drawing ->
                    val on = picked == drawing
                    val shape = RoundedCornerShape(20.dp)
                    val lift by animateDpAsState(if (on) (-3).dp else 0.dp, spring(dampingRatio = 0.55f), label = "lift")
                    Box(
                        Modifier.weight(1f).aspectRatio(1f).offset(y = lift).clip(shape)
                            .background(if (on) STICKER_TILES[drawing.ordinal % 4] else if (dark) Color(0xFF1F1F23) else Color(0xFFF7F5EE))
                            .border(if (on) 2.dp else 1.5.dp, if (on) t.text else t.line, shape)
                            .clickable(role = Role.RadioButton) { onPick(drawing) }
                            .semantics { contentDescription = drawing.title; selected = on }
                            .padding(10.dp),
                    ) { AvatarArt(drawing, Color.Transparent, Modifier.fillMaxSize()) }
                }
                repeat(4 - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

/** The tile behind the picked one, as on the design: four colours in turn. */
private val STICKER_TILES = listOf(Color(0xFFFFD23F), Color(0xFFF4A6D0), Color(0xFFC3B5FF), Color(0xFF5DC584))

/** The small drawings, six to a row. Only the picked one moves. */
@Composable
fun IconGrid(picked: CardIcon?, onPick: (ShapeKind) -> Unit) {
    val t = tones()
    Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        ShapeKind.picks.chunked(6).forEach { line ->
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                line.forEach { kind ->
                    val on = picked == CardIcon.Drawing(kind)
                    val shape = RoundedCornerShape(15.dp)
                    Box(
                        Modifier.weight(1f).height(52.dp).clip(shape)
                            .background(if (on) Palette.Marigold.copy(alpha = 0.28f) else Color.Transparent)
                            .border(1.5.dp, if (on) t.text else Color.Transparent, shape)
                            .clickable(role = Role.Button) { onPick(kind) }
                            .semantics(mergeDescendants = true) { contentDescription = kind.title; selected = on },
                        contentAlignment = Alignment.Center,
                    ) { CardSticker(CardIcon.Drawing(kind), size = 38.dp, still = !on) }
                }
                repeat(6 - line.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}
