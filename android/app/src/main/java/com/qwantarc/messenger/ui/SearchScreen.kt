package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.HitKind
import com.qwantarc.messenger.core.SearchHit
import com.qwantarc.messenger.core.SearchKind
import kotlinx.coroutines.delay

// Finding messages. The core does it, on this phone, in its encrypted
// database: the server can't.

/** What's looked for: words, everything with photos, links, files or polls in it, or one among the other. */
internal data class SearchWish(val words: String = "", val only: SearchKind? = null) {
    val isEmpty get() = words.isEmpty() && only == null

    /** Where there's nothing like it: "No photos with “goa”." */
    fun nothing(things: String = "messages", here: Boolean = false): String {
        val place = if (here) " here" else ""
        val what = only?.title?.lowercase() ?: things
        return if (words.isEmpty()) "No $what$place yet." else "No $what with “$words”$place."
    }
}

private val SearchKind.title
    get() = when (this) {
        SearchKind.PHOTOS -> "Photos"
        SearchKind.LINKS -> "Links"
        SearchKind.FILES -> "Files"
        SearchKind.POLLS -> "Polls"
    }

private val SearchKind.sign
    get() = when (this) {
        SearchKind.PHOTOS -> Glyphs.Photo
        SearchKind.LINKS -> Glyphs.Link
        SearchKind.FILES -> Glyphs.Doc
        SearchKind.POLLS -> Glyphs.Bars
    }

/** What a search found so far. */
internal class MessageSearch(private val model: AppViewModel, private val conversationId: String?) {
    /** What the hits are for. */
    var wish by mutableStateOf(SearchWish())
        private set
    var hits by mutableStateOf<List<SearchHit>>(emptyList())
        private set

    /** Why there's nothing, if it's how it was asked. */
    var note by mutableStateOf<String?>(null)
        private set

    /** Where the next page starts; null if this is all. */
    var next by mutableStateOf<String?>(null)
        private set

    suspend fun start(wanted: SearchWish) {
        if (wanted.isEmpty) {
            hits = emptyList()
            note = null
            next = null
            wish = wanted
            return
        }
        if (wanted == wish) return
        // Not at every letter. What was found stays until then.
        if (wanted.words != wish.words) delay(180)
        val page = model.search(wanted, conversationId, null)
        hits = page?.hits.orEmpty()
        note = page?.note
        next = page?.next
        wish = wanted
    }

    suspend fun more() {
        val after = next ?: return
        val wanted = wish
        val page = model.search(wanted, conversationId, after)
        // Something else is looked for by now.
        if (wish != wanted) return
        next = page?.next
        if (page != null) hits = (hits + page.hits).distinctBy { it.conversationId to it.messageId }
    }
}

/** Looks for messages as one types, in one chat or in all of them but locked ones. */
@Composable
internal fun rememberMessageSearch(model: AppViewModel, wish: SearchWish, conversationId: String?): MessageSearch {
    val search = remember(conversationId) { MessageSearch(model, conversationId) }
    LaunchedEffect(search, wish) { search.start(wish) }
    return search
}

/** As one scrolls through what was found, the keyboard makes room. */
@Composable
internal fun HidesKeyboard(list: LazyListState) {
    val focus = LocalFocusManager.current
    LaunchedEffect(list) { list.interactionSource.interactions.collect { if (it is DragInteraction.Start) focus.clearFocus() } }
}

/** Under the search field: only what has photos, links, files or polls. A second tap lets go of it. */
@Composable
internal fun SearchChips(only: SearchKind?, onOnly: (SearchKind?) -> Unit, modifier: Modifier = Modifier) {
    val t = tones()
    // It scrolls only if they don't fit.
    Row(
        modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        SearchKind.entries.forEach { kind ->
            val chosen = only == kind
            val source = remember { MutableInteractionSource() }
            Row(
                Modifier
                    .pressScale(source)
                    .height(36.dp)
                    .clip(CircleShape)
                    .background(if (chosen) t.text else t.surface)
                    .border(1.dp, if (chosen) t.text else t.line, CircleShape)
                    .clickable(interactionSource = source, indication = null, role = Role.Tab) { onOnly(if (chosen) null else kind) }
                    .semantics { selected = chosen; contentDescription = "Only ${kind.title.lowercase()}" }
                    .padding(start = 11.dp, end = 13.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                val color = if (chosen) t.home else t.text
                Box(Modifier.size(if (kind == SearchKind.POLLS) 16.dp else 18.dp)) { Icon(kind.sign, contentDescription = null, tint = color, modifier = Modifier.matchParentSize()) }
                Text(kind.title, color = color, fontSize = 14.5.sp, fontWeight = FontWeight.Medium, maxLines = 1)
            }
        }
    }
}

/** Over the chats, and over the messages, that were found. */
@Composable
internal fun FoundHeading(text: String, first: Boolean = false, below: Dp = 0.dp) {
    Text(
        text, fontSize = 13.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold, color = tones().secondary,
        // The header over the first one keeps room itself.
        modifier = Modifier.padding(start = 20.dp, end = 20.dp, top = if (first) 4.dp else 20.dp, bottom = below).semantics { heading() },
    )
}

/** What was found in a line: a little heavier, and marigold. */
private fun foundStyle(t: Tones) = SpanStyle(color = t.waits, fontWeight = FontWeight(650))

/** A name or a chat's title, and when it was. */
@Composable
private fun FoundTitle(title: AnnotatedString, ms: Long) {
    val t = tones()
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            title, fontSize = 16.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold, color = t.text,
            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f).alignByBaseline(),
        )
        Text(listTime(ms, LocalToday.current), fontSize = 13.sp, lineHeight = 20.sp, color = t.secondary, maxLines = 1, modifier = Modifier.alignByBaseline())
    }
}

/** A chat that was found by its name. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun FoundChatRow(chat: ConversationSummary, words: String, onLongClick: () -> Unit, onClick: () -> Unit) {
    val t = tones()
    val profiles = LocalProfiles.current
    val name = profiles.nameOf(chat)
    Row(
        Modifier.fillMaxWidth().combinedClickable(onClick = onClick, onLongClick = onLongClick).padding(horizontal = 20.dp, vertical = 9.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ChatAvatar(chat, size = (54 * LocalDensity.current.fontScale.coerceIn(1f, 1.33f)).toInt(), stamp = true)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            val title = remember(name, words, t) {
                buildAnnotatedString {
                    append(name)
                    name.partCalled(words)?.let { addStyle(foundStyle(t), it.first, it.last + 1) }
                }
            }
            FoundTitle(title, chat.lastActivityMs)
            Text(profiles.lastWords(chat), fontSize = 15.sp, lineHeight = 20.sp, color = t.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The messages that were found, as rows. More come as one gets to the end. */
internal fun LazyListScope.messageHits(search: MessageSearch, chatOf: (SearchHit) -> ConversationSummary?, onOpen: (Destination) -> Unit) {
    items(search.hits, key = { "hit:${it.conversationId}/${it.messageId}" }) { hit ->
        HitRow(hit, chatOf(hit)) { onOpen(Destination(hit.conversationId, hit.threadRoot, message = hit.messageId)) }
    }
    val next = search.next
    if (next != null) item(key = "hits-more") {
        LaunchedEffect(next) { search.more() }
        Spacer(Modifier.height(1.dp))
    }
}

/**
 * A message that was found: the [chat] it's in, and what it says. In that
 * chat's own search there's none, and it says who wrote it instead.
 */
@Composable
private fun HitRow(hit: SearchHit, chat: ConversationSummary?, onOpen: () -> Unit) {
    val t = tones()
    val profiles = LocalProfiles.current
    val who = if (hit.outgoing) "You" else profiles.nameOf(hit.sender)
    Column(
        Modifier.fillMaxWidth().clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen)
            .drawBehind {
                val line = 0.7.dp.toPx()
                drawRect(t.line, Offset(20.dp.toPx(), size.height - line), Size(size.width - 20.dp.toPx(), line))
            }
            .padding(horizontal = 20.dp, vertical = 11.dp),
    ) {
        FoundTitle(AnnotatedString(chat?.let(profiles::nameOf) ?: who), hit.sentAtMs)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            val sign = when (hit.kind) {
                HitKind.FILE -> SearchKind.FILES.sign
                HitKind.POLL -> SearchKind.POLLS.sign
                HitKind.MESSAGE -> null
            }
            Text(
                buildAnnotatedString {
                    // As in the chat list: who wrote it, where that isn't clear, and whether it's in a thread.
                    val inThread = hit.threadRoot != null
                    when {
                        chat != null && (hit.outgoing || chat.kind == ConversationKind.GROUP) -> append(if (inThread) "$who in a thread: " else "$who: ")
                        inThread -> append("In a thread: ")
                    }
                    if (sign != null) appendInlineContent(SIGN)
                    hit.text.forEach { run -> if (run.found) withStyle(foundStyle(t)) { append(run.text) } else append(run.text) }
                },
                inlineContent = if (sign == null) emptyMap() else mapOf(
                    SIGN to InlineTextContent(Placeholder(23.sp, 17.sp, PlaceholderVerticalAlign.TextCenter)) {
                        Icon(sign, contentDescription = null, tint = t.secondary, modifier = Modifier.fillMaxHeight().aspectRatio(1f))
                    },
                ),
                fontSize = 15.sp, lineHeight = 20.sp, color = t.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(top = 2.dp),
            )
            hit.picture?.let { Thumbnail(it, hit.messageId, Modifier.size(44.dp)) }
        }
    }
}

private const val SIGN = "sign"

/** How else one can ask, under an empty search. */
internal const val SEARCH_HELP = "Words, or parts of a search such as from:maya, has:photo, before:2026-12-01, or “several words” in quotes."

/** Searches one chat, which may be a locked one: it's open. */
@Composable
internal fun ChatSearchPage(state: UiState, model: AppViewModel, conversationId: String, onBack: () -> Unit, onOpen: (Destination) -> Unit) {
    val t = tones()
    var query by rememberSaveable { mutableStateOf("") }
    var only by rememberSaveable { mutableStateOf<SearchKind?>(null) }
    val wish = SearchWish(query.trim(), only)
    val search = rememberMessageSearch(model, wish, conversationId)
    val list = rememberLazyListState()
    // What's new starts at its top.
    LaunchedEffect(search.wish) { list.scrollToItem(0) }
    HidesKeyboard(list)
    BackHandler(onBack = onBack)
    HeaderPage(moved = { list.moved }, header = {
        Column(Modifier.statusBarsPadding()) {
            SearchBar("Search this chat", query, { query = it }, Modifier.padding(start = 16.dp, end = 12.dp, top = 8.dp), onCancel = onBack)
            SearchChips(only, { only = it }, Modifier.padding(top = 12.dp))
        }
    }) { top ->
        Box(Modifier.matchParentSize().background(t.home))
        LazyColumn(Modifier.fillMaxSize().imePadding(), state = list, contentPadding = remember(top) { top.withBottom(40.dp) }) {
            if (search.hits.isEmpty()) {
                item(key = "none") {
                    NothingHere(
                        when {
                            wish.isEmpty -> SEARCH_HELP
                            search.wish != wish -> ""
                            else -> search.note ?: wish.nothing(here = true)
                        },
                    )
                }
            }
            messageHits(search, chatOf = { null }, onOpen)
        }
    }
}
