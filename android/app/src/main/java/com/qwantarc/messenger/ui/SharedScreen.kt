package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.core.AttachmentKind
import com.qwantarc.messenger.core.AttachmentView
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.SharedKind

private val SharedKind.title: String
    get() = when (this) {
        SharedKind.MEDIA -> "Photos and videos"
        SharedKind.FILES -> "Files"
        SharedKind.LINKS -> "Links"
    }

private val SharedKind.nothing: String
    get() = when (this) {
        SharedKind.MEDIA -> "No photos or videos in this chat yet."
        SharedKind.FILES -> "No files in this chat yet."
        SharedKind.LINKS -> "No links in this chat yet."
    }

/** How many pictures there are side by side. */
private const val ACROSS = 3

/**
 * A chat's photos and videos, files and links, the latest first, as far as
 * this phone has them. Each opens the chat where it was sent.
 */
@Composable
internal fun SharedPage(model: AppViewModel, conversationId: String, onBack: () -> Unit, onOpen: (Destination) -> Unit) {
    val t = tones()
    var kind by rememberSaveable { mutableStateOf(SharedKind.MEDIA) }
    // Of this kind; null until it's been looked for.
    var messages by remember(kind) { mutableStateOf<List<MessageView>?>(null) }
    var more by remember(kind) { mutableStateOf(false) }
    val list = rememberLazyListState()
    LaunchedEffect(kind) {
        list.scrollToItem(0)
        val page = model.shared(conversationId, kind, null)
        messages = page?.messages.orEmpty()
        more = page?.more == true
    }

    fun open(message: MessageView) = onOpen(Destination(conversationId, message.threadRoot.takeUnless { message.alsoInChat }, message = message.id))

    BackHandler(onBack = onBack)
    HeaderPage(moved = { list.moved }, header = {
        Column(Modifier.fillMaxWidth().statusBarsPadding().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.padding(start = 16.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                RoundButton(Glyphs.Back, "Back to info", size = 40, onClick = onBack)
                Text(
                    "Photos, files and links", fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = t.text, textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f).semantics { heading() },
                )
                Spacer(Modifier.size(40.dp))
            }
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SharedKind.entries.forEach { FilterChip(it.title, selected = it == kind) { kind = it } }
            }
        }
    }) { top ->
        HomeGround(Modifier.matchParentSize())
        LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = remember(top) { top.withBottom(40.dp) }) {
            val all = messages.orEmpty()
            when (kind) {
                SharedKind.MEDIA -> {
                    val pictures = all.flatMap { message -> message.attachments.filter { it.isVisual }.map { message to it } }
                    items(pictures.chunked(ACROSS), key = { row -> "${row.first().first.id}/${row.first().second.position}" }) { row ->
                        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            row.forEach { (message, picture) -> Picture(message, picture, Modifier.weight(1f)) { open(message) } }
                            repeat(ACROSS - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                }
                SharedKind.FILES -> items(all, key = { it.id }) { message ->
                    message.attachments.filter { it.kind == AttachmentKind.FILE }.forEach { file ->
                        SharedRow(Glyphs.Doc, file.fileName.ifEmpty { "File" }, sizeText(LocalContext.current, file.size), message) { open(message) }
                    }
                }
                SharedKind.LINKS -> items(all, key = { it.id }) { message ->
                    val preview = message.preview
                    message.links.distinct().forEach { link ->
                        val title = preview?.takeIf { it.url == link }?.title.orEmpty()
                        SharedRow(Glyphs.ArrowUpRight, title.ifEmpty { siteOf(link) }, link, message) { open(message) }
                    }
                }
            }
            if (messages?.isEmpty() == true) {
                item(key = "none") {
                    Text(
                        kind.nothing, fontSize = 14.5.sp, color = t.secondary, textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 40.dp),
                    )
                }
            }
            if (more) {
                val last = all.last().id
                item(key = "more") {
                    LaunchedEffect(last) {
                        val page = model.shared(conversationId, kind, last)
                        messages = all + page?.messages.orEmpty()
                        more = page?.more == true
                    }
                    Spacer(Modifier.height(1.dp))
                }
            }
        }
    }
}

@Composable
private fun Picture(message: MessageView, picture: AttachmentView, modifier: Modifier, onOpen: () -> Unit) {
    val what = if (picture.kind == AttachmentKind.VIDEO) "Video" else "Photo"
    val who = if (message.outgoing) "you" else LocalProfiles.current.nameOf(message.sender)
    Box(
        modifier.aspectRatio(1f).clip(RoundedCornerShape(10.dp)).clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen)
            .semantics { contentDescription = "$what from $who, ${shortTime(message.sentAtMs)}" },
    ) { Thumbnail(picture, message.id, Modifier.fillMaxSize()) }
}

@Composable
private fun SharedRow(icon: ImageVector, title: String, detail: String, message: MessageView, onOpen: () -> Unit) {
    val t = tones()
    val who = if (message.outgoing) "You" else LocalProfiles.current.nameOf(message.sender)
    Row(
        Modifier.padding(horizontal = 8.dp).fillMaxWidth().clip(RoundedCornerShape(20.dp))
            .clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen).padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(42.dp).background(t.text.copy(alpha = 0.07f), RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
            Icon(icon, contentDescription = null, tint = t.text, modifier = Modifier.size(20.dp))
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Text(title, fontSize = 15.5.sp, fontWeight = FontWeight.Medium, color = t.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(detail, fontSize = 13.sp, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("$who · ${shortTime(message.sentAtMs)}", fontSize = 13.sp, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}
