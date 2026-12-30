package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.Destination
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.SearchHit
import kotlinx.coroutines.delay

// Finding messages. The core does it, on this phone, in its encrypted
// database: the server can't.

/** What a search found so far. */
internal class MessageSearch(private val model: AppViewModel, private val conversationId: String?) {
    var typed by mutableStateOf("")
        private set
    var hits by mutableStateOf<List<SearchHit>>(emptyList())
        private set

    /** Why there's nothing, if it's how it was asked. */
    var note by mutableStateOf<String?>(null)
        private set

    /** Where the next page starts; null if this is all. */
    var next by mutableStateOf<String?>(null)
        private set

    suspend fun start(words: String) {
        if (words.isEmpty()) {
            typed = ""
            hits = emptyList()
            note = null
            next = null
            return
        }
        // Not at every letter. What was found stays until then.
        delay(180)
        val page = model.search(words, conversationId, null)
        hits = page?.hits.orEmpty()
        note = page?.note
        next = page?.next
        typed = words
    }

    suspend fun more() {
        val after = next ?: return
        val words = typed
        val page = model.search(words, conversationId, after)
        // Something else is looked for by now.
        if (typed != words) return
        next = page?.next
        if (page != null) hits = (hits + page.hits).distinctBy { it.conversationId to it.messageId }
    }
}

/** Looks for messages as one types, in one chat or in all of them but locked ones. */
@Composable
internal fun rememberMessageSearch(model: AppViewModel, words: String, conversationId: String?): MessageSearch {
    val search = remember(conversationId) { MessageSearch(model, conversationId) }
    LaunchedEffect(search, words) { search.start(words) }
    return search
}

/** The messages that were found, as rows. More come as one gets to the end. */
internal fun LazyListScope.messageHits(search: MessageSearch, chatOf: (SearchHit) -> String?, onOpen: (Destination) -> Unit) {
    items(search.hits, key = { "hit:${it.conversationId}/${it.messageId}" }) { hit ->
        HitRow(hit, chatOf(hit)) { onOpen(Destination(hit.conversationId, hit.threadRoot, message = hit.messageId)) }
    }
    val next = search.next
    if (next != null) item(key = "hits-more") {
        LaunchedEffect(next) { search.more() }
        Spacer(Modifier.height(1.dp))
    }
}

@Composable
private fun HitRow(hit: SearchHit, chat: String?, onOpen: () -> Unit) {
    val t = tones()
    val who = if (hit.outgoing) "You" else LocalProfiles.current.nameOf(hit.sender)
    Row(
        Modifier.padding(horizontal = 8.dp).fillMaxWidth().clip(RoundedCornerShape(20.dp))
            .clickable(onClickLabel = "Open in the chat", role = Role.Button, onClick = onOpen).padding(horizontal = 12.dp, vertical = 9.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Avatar(hit.sender, size = 38, stamp = true)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    listOfNotNull(who, chat?.takeIf { it != who }, "in a thread".takeIf { hit.threadRoot != null }).joinToString(" · "),
                    fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold, color = t.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                )
                Text(shortTime(hit.sentAtMs), fontSize = 13.sp, color = t.secondary)
            }
            Text(
                buildAnnotatedString {
                    hit.text.forEach { run ->
                        // Not by its colour alone.
                        if (run.found) withStyle(SpanStyle(color = t.text, fontWeight = FontWeight.Bold)) { append(run.text) } else append(run.text)
                    }
                },
                fontSize = 14.5.sp, lineHeight = 19.sp, color = t.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** How else one can ask, under an empty search. */
internal const val SEARCH_HELP = "Words, or parts of a search such as from:maya, has:photo, before:2026-12-01, or “several words” in quotes."

/** Searches one chat, which may be a locked one: it's open. */
@Composable
internal fun ChatSearchPage(state: UiState, model: AppViewModel, conversationId: String, onBack: () -> Unit, onOpen: (Destination) -> Unit) {
    val t = tones()
    var query by rememberSaveable { mutableStateOf("") }
    val words = query.trim()
    val search = rememberMessageSearch(model, words, conversationId)
    val list = rememberLazyListState()
    // What's new starts at its top.
    LaunchedEffect(search.typed) { list.scrollToItem(0) }
    BackHandler(onBack = onBack)
    HeaderPage(moved = { list.moved }, header = {
        SearchBar("Search this chat", query, { query = it }, Modifier.statusBarsPadding().padding(start = 16.dp, end = 12.dp, top = 8.dp), onCancel = onBack)
    }) { top ->
        HomeGround(Modifier.matchParentSize())
        LazyColumn(Modifier.fillMaxSize().imePadding(), state = list, contentPadding = remember(top) { top.withBottom(40.dp) }) {
            if (search.hits.isEmpty()) {
                item(key = "none") {
                    Text(
                        when {
                            words.isEmpty() -> SEARCH_HELP
                            search.typed != words -> ""
                            else -> search.note ?: "No messages with “$words” here."
                        },
                        fontSize = 14.5.sp, lineHeight = 20.sp, color = t.secondary, textAlign = TextAlign.Center,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 30.dp, vertical = 40.dp),
                    )
                }
            }
            messageHits(search, chatOf = { null }, onOpen)
        }
    }
}

/** The line over the messages in the results of the chat list's search. */
@Composable
internal fun FoundTitle(text: String) {
    Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 14.dp, bottom = 6.dp)) {
        Text(text, style = displayStyle(22.sp), color = tones().text, modifier = Modifier.semantics { heading() })
    }
}
