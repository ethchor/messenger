package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.NotificationLevel
import com.qwantarc.messenger.core.maxKeywords
import com.qwantarc.messenger.core.mentionBeingTyped
import kotlinx.coroutines.launch

// Mentions: picking someone after "@", how a mention looks in a message and
// on a chat's row, what a group notifies for, and keywords. The core finds
// the mentions in a text; these only draw what it says. The iPhone app has
// the same (Mentions.swift).

// ---- while typing ----

/** Whom a message being written can mention. */
data class Mentionable(
    /** Usernames, without ours. */
    val people: List<String> = emptyList(),
    /** How many people `@everyone` notifies. Null where it isn't offered. */
    val everyone: Int? = null,
)

private const val EVERYONE = "everyone"

/**
 * The people a name being typed after "@" could be, in a card over the
 * composer; nothing while none is. [whoIsHere] is asked when one starts.
 */
@Composable
internal fun MentionPicker(field: TextFieldValue, whoIsHere: suspend () -> Mentionable, onPick: (TextFieldValue) -> Unit) {
    val name = remember(field.text, field.selection) {
        if (field.selection.collapsed) mentionBeingTyped(field.text.substring(0, field.selection.start)) else null
    }
    val profiles = LocalProfiles.current
    var here by remember { mutableStateOf(Mentionable()) }
    // Picked: "maya" needs no list again because "mayank" is here too.
    var picked by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(name != null) { if (name != null) here = whoIsHere() }
    if (name == null || field.text == picked) return
    val everyone = here.everyone
    // Everyone comes last, so it isn't picked by accident.
    val matches = here.people.filter { it.startsWith(name) || profiles.isNamed(it, name) } +
        listOfNotNull(EVERYONE.takeIf { everyone != null && it.startsWith(name) })
    // The whole name is there: nothing left to pick.
    if (matches.isEmpty() || matches == listOf(name)) return

    val t = tones()
    val shape = RoundedCornerShape(20.dp)
    val rowHeight = 46.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)
    LazyColumn(
        Modifier
            .padding(start = 10.dp, end = 10.dp, top = 6.dp)
            .fillMaxWidth()
            // Four and a bit, so it shows when there are more.
            .heightIn(max = rowHeight * 4.4f)
            .clip(shape)
            .background(t.surface)
            .border(1.dp, Kit.cardLine(), shape)
            .semantics { paneTitle = "People to mention" },
    ) {
        items(matches, key = { it }) { person ->
            Row(
                Modifier.fillMaxWidth().height(rowHeight)
                    .clickable(role = Role.Button) {
                        val written = field.withMention(person)
                        picked = written.text
                        onPick(written)
                    }
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (person == EVERYONE) {
                    Box(
                        Modifier.size(28.dp).clip(RoundedCornerShape(9.dp)).background(Palette.Marigold),
                        contentAlignment = Alignment.Center,
                    ) { Icon(Glyphs.People, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(16.dp)) }
                } else {
                    Avatar(person, size = 28, stamp = true)
                }
                val called = if (person == EVERYONE) person else profiles.bareNameOf(person)
                Text(
                    called, fontSize = 16.sp, fontWeight = FontWeight.Medium, color = t.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                )
                if (called != person) Text("@$person", fontSize = 13.sp, color = t.secondary, maxLines = 1)
                if (person == EVERYONE) {
                    Text("Notifies all $everyone", fontSize = 13.sp, color = t.secondary, textAlign = TextAlign.End, modifier = Modifier.weight(1f))
                }
            }
        }
    }
}

/** Whether one of the words in someone's name starts with what's typed. */
private fun Profiles.isNamed(username: String, typed: String): Boolean =
    typed.isNotEmpty() && this[username]?.name.orEmpty().split(' ').any { it.plain().startsWith(typed.plain()) }

/** The text with [person] where a name was being typed, and the cursor behind it. */
private fun TextFieldValue.withMention(person: String): TextFieldValue {
    val end = selection.start
    val at = text.substring(0, end).lastIndexOf('@')
    if (at < 0) return this
    val rest = text.substring(end)
    // A space to go on typing after, unless there's something there.
    val space = rest.firstOrNull()?.let { it.isLetterOrDigit() || it == '@' } ?: true
    val written = text.substring(0, at) + "@" + person + if (space) " " else ""
    return TextFieldValue(written + rest, TextRange(written.length))
}

/** Before `@everyone` goes to a lot of people. */
@Composable
internal fun NotifyAllDialog(people: Int, onSend: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Notify all $people?") },
        text = { Text("@everyone notifies everyone here, also those who only hear about mentions.") },
        confirmButton = { TextButton(onClick = { onDismiss(); onSend() }) { Text("Send to everyone") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

// ---- in a message ----

/**
 * The text, with its mentions bold, what's for us bolder and on marigold, and
 * its links underlined. A mention shows the name we know the person by.
 */
internal fun MessageView.words(profiles: Profiles): AnnotatedString {
    if (runs.isEmpty()) return AnnotatedString(text)
    return buildAnnotatedString {
        for (run in runs) {
            val start = length
            val piece = run.mention?.let { "@" + profiles.nameOf(it) } ?: run.text
            when {
                run.forUs -> withStyle(SpanStyle(fontWeight = FontWeight.ExtraBold, color = Palette.Ink, background = Palette.Marigold)) { append(piece) }
                run.mention != null -> withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(piece) }
                else -> append(piece)
            }
            run.link?.let { link ->
                addStyle(SpanStyle(textDecoration = TextDecoration.Underline), start, length)
                addStringAnnotation(LINK, link, start, length)
            }
        }
    }
}

/** For TalkBack: a mention is read as the person's name, a link as the site it goes to. */
internal fun Modifier.spokenWords(message: MessageView, profiles: Profiles): Modifier =
    if (message.runs.isEmpty()) {
        this
    } else {
        semantics {
            contentDescription = message.runs.joinToString("") { run ->
                run.link?.let { "link to ${siteOf(it)}" } ?: run.mention?.let { profiles.nameOf(it) } ?: run.text
            }
        }
    }

// ---- on a chat ----

/** The @ on a chat with something for us in it: a mention, or an answer. */
@Composable
internal fun MentionBadge(count: Int) {
    Box(
        Modifier
            .defaultMinSize(minWidth = 24.dp, minHeight = 24.dp)
            .background(Palette.Marigold, CircleShape)
            .border(1.5.dp, tones().stampLine, CircleShape)
            .clearAndSetSemantics { contentDescription = "$count for you" },
        contentAlignment = Alignment.Center,
    ) {
        Text("@", color = Palette.Ink, fontSize = 14.sp, fontWeight = FontWeight.ExtraBold, lineHeight = 14.sp)
    }
}

internal val NotificationLevel.title: String
    get() = when (this) {
        NotificationLevel.ALL -> "All messages"
        NotificationLevel.FOR_US -> "Mentions and replies"
    }

// ---- keywords ----

/** Settings → Notifications → Keywords: words that count as a mention of us. */
@Composable
internal fun KeywordsScreen(model: AppViewModel, onBack: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    var words by remember { mutableStateOf<List<String>>(emptyList()) }
    var typed by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    val ready = typed.isNotBlank()
    LaunchedEffect(Unit) { words = model.keywords() }
    BackHandler(onBack = onBack)

    fun add() {
        val word = typed.trim()
        if (word.isEmpty()) return
        scope.launch {
            problem = model.addKeyword(word)
            if (problem == null) typed = ""
            words = model.keywords()
        }
    }

    KitPage("Keywords", onBack, back = "Notifications") {
        KitCard {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(start = 14.dp, end = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                BasicTextField(
                    value = typed,
                    onValueChange = { typed = it },
                    singleLine = true,
                    textStyle = TextStyle(color = t.text, fontSize = 16.sp),
                    cursorBrush = SolidColor(t.text),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { add() }),
                    modifier = Modifier.weight(1f),
                    decorationBox = { field ->
                        Box(contentAlignment = Alignment.CenterStart) {
                            if (typed.isEmpty()) Text("Your first name, a project…", color = t.secondary, fontSize = 16.sp)
                            field()
                        }
                    },
                )
                Text(
                    "Add", fontSize = 15.sp, fontWeight = FontWeight.Bold, color = if (ready) Palette.Ink else t.secondary,
                    modifier = Modifier.clip(CircleShape).background(if (ready) Palette.Marigold else t.line)
                        .clickable(enabled = ready, role = Role.Button) { add() }
                        .padding(horizontal = 14.dp, vertical = 7.dp),
                )
            }
        }
        problem?.let { KitFoot(it, color = t.danger) }
        if (words.isNotEmpty()) {
            KitCard {
                words.forEach { word ->
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(start = 14.dp, end = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(word, fontSize = 16.sp, color = t.text, modifier = Modifier.weight(1f))
                        Box(
                            Modifier.size(44.dp).clip(CircleShape)
                                .clickable(role = Role.Button) {
                                    scope.launch {
                                        problem = model.removeKeyword(word)
                                        words = model.keywords()
                                    }
                                }
                                .semantics { contentDescription = "Remove $word" },
                            contentAlignment = Alignment.Center,
                        ) { Icon(Glyphs.Close, contentDescription = null, tint = t.secondary, modifier = Modifier.size(16.dp)) }
                    }
                }
            }
        }
        KitFoot(
            "In a group, a message with one of these words counts as a mention of you: the whole word, in capitals or not. " +
                "Up to ${maxKeywords()}. Only your own devices know them.",
        )
    }
}
