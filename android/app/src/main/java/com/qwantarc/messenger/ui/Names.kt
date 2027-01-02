package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.PersonProfile
import com.qwantarc.messenger.core.PersonStatus
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.text.Normalizer
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.TemporalAdjusters
import java.time.temporal.WeekFields
import java.util.Locale

// What people are called, and what they say about themselves: their name,
// what they do, a status, and what time it is for them. Usernames stay what
// everything is looked up by; these only change what's shown. The iPhone app
// has the same (Names.swift).

/** What we know of everyone, by username ([LocalProfiles], or `state.profiles`). */
typealias Profiles = Map<String, PersonProfile>

/**
 * What to call someone: their name, or their username if they have none.
 * Both, where the name alone could be someone else we know.
 */
fun Profiles.nameOf(username: String): String = this[username]?.shown.orEmpty().ifEmpty { username }

/** The same without the username, for where that stands right below. */
fun Profiles.bareNameOf(username: String): String = this[username]?.name.orEmpty().ifEmpty { username }

/** A 1:1 chat is called what the other person is. */
fun Profiles.nameOf(chat: ConversationSummary): String =
    if (chat.kind == ConversationKind.DIRECT) nameOf(chat.title) else chat.title

/**
 * Who said something, and where: "Mira in Goa 2027", "You in Family", and in a
 * 1:1 chat "Dev", or "You to Dev".
 */
fun whoAndWhere(who: String, ours: Boolean, chat: String, isGroup: Boolean): String = when {
    isGroup -> "$who in $chat"
    ours -> "$who to $chat"
    else -> who
}

/** Whether someone's name or username has [query] in it. */
fun Profiles.isCalled(username: String, query: String): Boolean {
    val wanted = query.trim().removePrefix("@").plain()
    return username.contains(wanted) || bareNameOf(username).plain().contains(wanted)
}

fun Profiles.isCalled(chat: ConversationSummary, query: String): Boolean =
    if (chat.kind == ConversationKind.DIRECT) isCalled(chat.title, query) else chat.title.plain().contains(query.trim().plain())

/** Where [query] is in this name, as [isCalled] finds it. */
fun String.partCalled(query: String): IntRange? {
    val wanted = query.trim().removePrefix("@").plain()
    if (wanted.isEmpty()) return null
    // Without accents it can be shorter.
    val plain = StringBuilder()
    val from = mutableListOf<Int>()
    forEachIndexed { at, letter -> letter.toString().plain().forEach { plain.append(it); from += at } }
    val start = plain.indexOf(wanted).takeIf { it >= 0 } ?: return null
    return from[start]..from[start + wanted.length - 1]
}

/** Under a chat's name in a list: the last that was said in it. */
fun Profiles.lastWords(chat: ConversationSummary): String {
    val text = chat.lastMessage
    val sender = chat.lastSender
    return when {
        chat.leaving -> "Leaving…"
        // A locked chat keeps what's in it to itself.
        chat.locked -> "Locked chat"
        text == null -> if (chat.active) "No messages yet" else "This chat has ended"
        chat.kind == ConversationKind.GROUP && !sender.isNullOrEmpty() ->
            if (chat.lastInThread) "${nameOf(sender)} in a thread: $text" else "${nameOf(sender)}: $text"
        chat.lastInThread -> "In a thread: $text"
        else -> text
    }
}

/** "@maya · Designer" */
fun Profiles.handleAndTitle(username: String): String {
    val title = this[username]?.title.orEmpty()
    return if (title.isEmpty()) "@$username" else "@$username · $title"
}

/** Someone's status, unless its time is over. */
fun Profiles.statusOf(username: String, now: Long = System.currentTimeMillis()): PersonStatus? =
    this[username]?.status?.takeIf { status -> status.untilMs?.let { it > now } ?: true }

/** Someone's clock, if they show it. */
fun Profiles.timeZoneOf(username: String): ZoneId? {
    val zone = this[username]?.timeZone.orEmpty()
    return if (zone.isEmpty()) null else runCatching { ZoneId.of(zone) }.getOrNull()
}

/** Small letters without accents, so "jose" finds "José". */
internal fun String.plain(): String =
    Normalizer.normalize(this, Normalizer.Form.NFD).replace(ACCENTS, "").lowercase()

private val ACCENTS = Regex("\\p{Mn}+")

/** For someone without a picture: the first letter of their name, or the first emoji. */
fun initialOf(name: String): String =
    if (name.isEmpty()) "" else name.substring(0, name.offsetByCodePoints(0, 1)).uppercase()

/** "🌴 On leave until 3 Jan" */
fun PersonStatus.line(now: Long = System.currentTimeMillis()): String =
    listOf(emoji, words(now)).filter { it.isNotEmpty() }.joinToString(" ")

/** The same without its emoji: "On leave until 3 Jan". */
fun PersonStatus.words(now: Long = System.currentTimeMillis()): String =
    listOf(text, untilMs?.let { untilWhen(it, now) }.orEmpty()).filter { it.isNotEmpty() }.joinToString(" ")

/** "until 2:30 PM", "until tomorrow", "until 3 Jan", "until 3 Jan, 9:00 AM". */
fun untilWhen(ms: Long, now: Long = System.currentTimeMillis()): String {
    val zone = ZoneId.systemDefault()
    val end = Instant.ofEpochMilli(ms).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val time = hourAndMinute(end)
    if (end.toLocalDate() == today) return "until $time"
    val day = if (end.toLocalDate() == today.plusDays(1)) "tomorrow" else end.format(DateTimeFormatter.ofPattern("d MMM"))
    // Midnight is where a whole day ends: the day says enough.
    return if (end == end.toLocalDate().atStartOfDay(zone)) "until $day" else "until $day, $time"
}

/** What a clock in another time zone says: "11:40 PM". */
fun clockIn(zone: ZoneId, now: Long = System.currentTimeMillis()): String =
    hourAndMinute(Instant.ofEpochMilli(now).atZone(zone))

/** The time in milliseconds, and again at every full minute: for clocks, and for what ends. */
@Composable
internal fun everyMinute(): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    EveryMinute { now = System.currentTimeMillis() }
    return now
}

/** The day it is. */
val LocalToday = compositionLocalOf<LocalDate> { LocalDate.now() }

/** The same, for who provides it: another one once midnight went by. */
@Composable
internal fun today(): LocalDate {
    var day by remember { mutableStateOf(LocalDate.now()) }
    EveryMinute { day = LocalDate.now() }
    return day
}

@Composable
private fun EveryMinute(look: () -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) {
        // Not while the app is away; it's right again as soon as it's back.
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                look()
                delay(MINUTE - System.currentTimeMillis() % MINUTE)
            }
        }
    }
}

private const val MINUTE = 60_000L
private const val DAY = 24 * 60 * MINUTE

// ---- about someone ----

/** In a list: someone's status and the time where they are, or nothing. */
@Composable
fun PersonNow(username: String) {
    val profiles = LocalProfiles.current
    val person = profiles[username] ?: return
    if (person.status == null && person.timeZone.isEmpty()) return
    val now = everyMinute()
    val line = listOfNotNull(
        profiles.statusOf(username, now)?.line(now),
        profiles.timeZoneOf(username)?.let { "${clockIn(it, now)} there" },
    ).joinToString(" · ")
    if (line.isNotEmpty()) {
        Text(line, color = tones().secondary, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** On someone's page: their pronouns, what they do, their status and their time. */
@Composable
fun PersonDetails(username: String) {
    val profiles = LocalProfiles.current
    val person = profiles[username] ?: return
    val now = everyMinute()
    val t = tones()
    val about = listOf(person.title, person.pronouns).filter { it.isNotEmpty() }.joinToString(" · ")
    val status = profiles.statusOf(username, now)
    val zone = profiles.timeZoneOf(username)
    if (about.isEmpty() && status == null && zone == null) return
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (about.isNotEmpty()) Text(about, color = t.text, fontSize = 14.5.sp, textAlign = TextAlign.Center)
        if (status != null) {
            val shape = RoundedCornerShape(16.dp)
            Text(
                status.line(now), color = t.text, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center,
                modifier = Modifier.background(t.surface, shape).border(1.dp, t.line, shape).padding(horizontal = 12.dp, vertical = 6.dp),
            )
        }
        if (zone != null) Text("${clockIn(zone, now)} there", color = t.secondary, fontSize = 13.5.sp)
    }
}

/** Over the composer of a 1:1 chat, when there's something to know before writing. */
@Composable
fun WritingToThem(username: String) {
    val profiles = LocalProfiles.current
    val now = everyMinute()
    val said = profiles.whenWriting(username, now)
    if (said.isEmpty()) return
    val t = tones()
    val shape = RoundedCornerShape(13.dp)
    Box(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 6.dp), contentAlignment = Alignment.Center) {
        Text(
            said, color = t.secondary, fontSize = 12.5.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium,
            textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.background(t.surface, shape).border(1.dp, t.line, shape).padding(horizontal = 12.dp, vertical = 5.dp),
        )
    }
}

/** "Maya: 🌴 On leave until 3 Jan · 11:40 PM there". Their time only where it isn't ours. */
private fun Profiles.whenWriting(username: String, now: Long): String {
    val name = bareNameOf(username)
    val instant = Instant.ofEpochMilli(now)
    val ours = ZoneId.systemDefault().rules.getOffset(instant)
    val time = timeZoneOf(username)?.takeIf { it.rules.getOffset(instant) != ours }?.let { clockIn(it, now) }
    val status = statusOf(username, now)?.line(now)
    return when {
        status != null && time != null -> "$name: $status · $time there"
        status != null -> "$name: $status"
        time != null -> "It’s $time for $name"
        else -> ""
    }
}

// ---- about us ----

private data class About(val name: String, val title: String, val pronouns: String)

private fun aboutOf(profile: PersonProfile?) =
    About(profile?.name.orEmpty(), profile?.title.orEmpty(), profile?.pronouns.orEmpty())

/** You → Profile: what others call you, and what you do. */
@Composable
fun AboutYouCard(state: UiState, model: AppViewModel, onStatus: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    val username = state.account?.username ?: ""
    val saved = aboutOf(state.myProfile)
    // What was saved when the fields were last filled in.
    var known by remember { mutableStateOf(saved) }
    var typed by remember { mutableStateOf(saved) }
    var saving by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val showsTime = !state.myProfile?.timeZone.isNullOrEmpty()
    var showing by remember(showsTime) { mutableStateOf(showsTime) }

    // Changed on another of our devices: what's being typed stays.
    LaunchedEffect(saved) {
        typed = About(
            name = if (typed.name == known.name) saved.name else typed.name,
            title = if (typed.title == known.title) saved.title else typed.title,
            pronouns = if (typed.pronouns == known.pronouns) saved.pronouns else typed.pronouns,
        )
        known = saved
    }

    fun save() {
        if (saving || typed == known) return
        saving = true
        val about = typed
        scope.launch {
            problem = model.setAbout(about.name, about.pronouns, about.title)
            // As it was kept: without spaces around it, say.
            if (problem == null && typed == about) {
                known = aboutOf(model.state.value.myProfile)
                typed = known
            }
            saving = false
        }
    }

    KitLabel("About you")
    KitCard(radius = 24.dp) {
        AboutField("Name", hint = username, value = typed.name, capitals = KeyboardCapitalization.Words, onDone = ::save) { typed = typed.copy(name = it) }
        AboutField("What you do", hint = "Designer", value = typed.title, capitals = KeyboardCapitalization.Sentences, onDone = ::save) { typed = typed.copy(title = it) }
        AboutField("Pronouns", hint = "they/them", value = typed.pronouns, capitals = KeyboardCapitalization.None, onDone = ::save) { typed = typed.copy(pronouns = it) }
    }
    problem?.let { KitFoot(it, color = t.danger) }
    if (typed != known) {
        MarigoldButton(if (saving) "Saving…" else "Save", Modifier.fillMaxWidth(), enabled = !saving) { save() }
    }
    val now = everyMinute()
    KitCard(radius = 24.dp) {
        KitRow(
            "Status",
            hint = state.profiles.statusOf(username, now)?.line(now) ?: "What you’re up to, for as long as you like",
            modifier = Modifier.clickable(role = Role.Button, onClick = onStatus),
        ) { KitChevron() }
        SwitchRow("Show my local time", showing, supporting = "Others see what time it is for you, so roughly where you are") { on ->
            showing = on
            scope.launch {
                model.showLocalTime(on)
                showing = !model.state.value.myProfile?.timeZone.isNullOrEmpty()
            }
        }
    }
    KitFoot("All of it is up to you. Everyone you chat with sees it, sealed like your messages, and they still find you by @$username.")
}

/** A label, and what's written for it at the end of the row. */
@Composable
private fun AboutField(label: String, hint: String, value: String, capitals: KeyboardCapitalization, onDone: () -> Unit, onChange: (String) -> Unit) {
    val t = tones()
    Row(
        Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // The field says it.
        Text(label, color = t.text, fontSize = 16.sp, modifier = Modifier.clearAndSetSemantics {})
        BasicTextField(
            value = value,
            onValueChange = onChange,
            singleLine = true,
            textStyle = TextStyle(color = t.text, fontSize = 16.sp, textAlign = TextAlign.End),
            cursorBrush = SolidColor(t.text),
            keyboardOptions = KeyboardOptions(capitalization = capitals, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { onDone() }),
            modifier = Modifier.weight(1f).semantics { contentDescription = label },
            decorationBox = { field ->
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                    if (value.isEmpty()) Text(hint, color = t.secondary, fontSize = 16.sp)
                    field()
                }
            },
        )
    }
}

/** How long a status stays. */
private enum class StatusTime(val title: String) {
    NEVER("Until I clear it"),
    HALF_HOUR("30 minutes"),
    HOUR("1 hour"),
    FOUR_HOURS("4 hours"),
    TODAY("Today"),
    WEEK("This week"),
    DATE("Pick a day"),
    ;

    /** When it ends, in milliseconds. Null: when it's cleared. */
    fun end(picked: Long): Long? {
        val now = ZonedDateTime.now()
        val end: ZonedDateTime = when (this) {
            NEVER -> return null
            HALF_HOUR -> now.plusMinutes(30)
            HOUR -> now.plusHours(1)
            FOUR_HOURS -> now.plusHours(4)
            TODAY -> now.toLocalDate().plusDays(1).atStartOfDay(now.zone)
            WEEK -> now.toLocalDate().with(TemporalAdjusters.next(WeekFields.of(Locale.getDefault()).firstDayOfWeek)).atStartOfDay(now.zone)
            DATE -> return picked
        }
        return end.toInstant().toEpochMilli()
    }
}

/** A status to start from. */
private class StatusIdea(val emoji: String, val text: String, val time: StatusTime)

private val STATUS_IDEAS = listOf(
    StatusIdea("📅", "In a meeting", StatusTime.HOUR),
    StatusIdea("🎯", "Focusing", StatusTime.FOUR_HOURS),
    StatusIdea("🚌", "On the way", StatusTime.HALF_HOUR),
    StatusIdea("🏡", "Working from home", StatusTime.TODAY),
    StatusIdea("🤒", "Out sick", StatusTime.TODAY),
    StatusIdea("🌴", "On leave", StatusTime.DATE),
)

/** A week from now, at the start of the day. */
private fun inAWeek(): Long = LocalDate.now().plusDays(7).atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli()

/** You → Status: an emoji, a few words, and when it goes by itself. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun StatusPage(state: UiState, model: AppViewModel, back: String, onBack: () -> Unit) {
    val t = tones()
    val scope = rememberCoroutineScope()
    val current = state.profiles.statusOf(state.account?.username ?: "", everyMinute())
    var emoji by rememberSaveable { mutableStateOf(current?.emoji ?: "") }
    var text by rememberSaveable { mutableStateOf(current?.text ?: "") }
    var time by rememberSaveable { mutableStateOf(if (current?.untilMs == null) StatusTime.NEVER else StatusTime.DATE) }
    var picked by rememberSaveable { mutableStateOf(current?.untilMs ?: inAWeek()) }
    var pickingEmoji by remember { mutableStateOf(false) }
    var pickingDay by remember { mutableStateOf(false) }
    var pickingTime by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val empty = emoji.isEmpty() && text.isBlank()
    val end = Instant.ofEpochMilli(picked).atZone(ZoneId.systemDefault())

    fun save(status: PersonStatus?) {
        if (saving) return
        saving = true
        scope.launch {
            problem = model.setStatus(status)
            saving = false
            if (problem == null) onBack()
        }
    }

    BackHandler(onBack = onBack)
    KitPage("Status", onBack, back = back) {
        KitCard(radius = 24.dp) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 62.dp).padding(start = 10.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    Modifier.size(44.dp).clip(CircleShape).background(t.home).border(1.dp, t.line, CircleShape)
                        .clickable(role = Role.Button) { pickingEmoji = true }
                        .semantics { contentDescription = if (emoji.isEmpty()) "Pick an emoji" else "Emoji $emoji. Pick another" },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        emoji.ifEmpty { "🙂" }, fontSize = 22.sp,
                        modifier = Modifier.alpha(if (emoji.isEmpty()) 0.4f else 1f).clearAndSetSemantics {},
                    )
                }
                BasicTextField(
                    value = text,
                    onValueChange = { text = it },
                    singleLine = true,
                    textStyle = TextStyle(color = t.text, fontSize = 16.sp),
                    cursorBrush = SolidColor(t.text),
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                    modifier = Modifier.weight(1f).semantics { contentDescription = "What are you up to?" },
                    decorationBox = { field ->
                        Box(contentAlignment = Alignment.CenterStart) {
                            if (text.isEmpty()) Text("What are you up to?", color = t.secondary, fontSize = 16.sp)
                            field()
                        }
                    },
                )
                if (!empty) {
                    Box(
                        Modifier.size(44.dp).clip(CircleShape)
                            .clickable(role = Role.Button) { emoji = ""; text = "" }
                            .semantics { contentDescription = "Empty both" },
                        contentAlignment = Alignment.Center,
                    ) { Icon(Glyphs.Close, contentDescription = null, tint = t.secondary, modifier = Modifier.size(16.dp)) }
                }
            }
        }
        FlowRow(
            Modifier.fillMaxWidth().padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            STATUS_IDEAS.forEach { idea ->
                FilterChip("${idea.emoji} ${idea.text}", selected = emoji == idea.emoji && text == idea.text) {
                    emoji = idea.emoji
                    text = idea.text
                    time = idea.time
                }
            }
        }
        KitLabel("How long")
        FlowRow(
            Modifier.fillMaxWidth().padding(vertical = 2.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            StatusTime.entries.forEach { choice -> FilterChip(choice.title, selected = time == choice) { time = choice } }
        }
        if (time == StatusTime.DATE) {
            KitCard(radius = 24.dp) {
                KitRow("Until") {
                    PickedValue(end.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)), "Pick another day") { pickingDay = true }
                    PickedValue(hourAndMinute(end), "Pick another time") { pickingTime = true }
                }
            }
        }
        problem?.let { KitFoot(it, color = t.danger) }
        Row(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (current != null) {
                Box(
                    Modifier.weight(1f).heightIn(min = 46.dp).clip(CircleShape).border(1.5.dp, t.text, CircleShape)
                        .clickable(enabled = !saving, role = Role.Button) { save(null) },
                    contentAlignment = Alignment.Center,
                ) { Text("Clear", color = t.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold) }
            }
            MarigoldButton("Set status", Modifier.weight(1f), enabled = !empty && !saving) {
                save(PersonStatus(emoji = emoji, text = text, untilMs = time.end(picked)))
            }
        }
        KitFoot("Everyone you chat with sees it, sealed like your messages. It goes when its time is over, also while your phone is off.")
    }

    if (pickingEmoji) EmojiPickerSheet(onPick = { emoji = it }, onDismiss = { pickingEmoji = false })
    if (pickingDay) PickDay(end.toLocalDate(), onDismiss = { pickingDay = false }) { picked = end.with(it).toInstant().toEpochMilli() }
    if (pickingTime) PickTime(end.toLocalTime(), onDismiss = { pickingTime = false }) { picked = end.with(it).toInstant().toEpochMilli() }
}

/** A day or a time in a row; a tap picks another. */
@Composable
internal fun PickedValue(value: String, action: String, onClick: () -> Unit) {
    val t = tones()
    val shape = RoundedCornerShape(12.dp)
    Text(
        value, color = t.text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1,
        modifier = Modifier.clip(shape).background(t.home).border(1.dp, t.line, shape)
            .clickable(role = Role.Button, onClickLabel = action, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 9.dp),
    )
}

/** Today or later; with [past], a day that was, up to today. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PickDay(day: LocalDate, past: Boolean = false, onDismiss: () -> Unit, onPick: (LocalDate) -> Unit) {
    val today = remember { LocalDate.now() }
    // The picker counts whole days from 1970, whatever the time zone.
    val state = rememberDatePickerState(
        initialSelectedDateMillis = day.toEpochDay() * DAY,
        selectableDates = remember {
            object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) =
                    if (past) utcTimeMillis <= today.toEpochDay() * DAY else utcTimeMillis >= today.toEpochDay() * DAY
                override fun isSelectableYear(year: Int) = if (past) year <= today.year else year >= today.year
            }
        },
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(onClick = {
                state.selectedDateMillis?.let { onPick(LocalDate.ofEpochDay(it / DAY)) }
                onDismiss()
            }) { Text("Set") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    ) { DatePicker(state) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PickTime(time: LocalTime, title: String = "Until", onDismiss: () -> Unit, onPick: (LocalTime) -> Unit) {
    val state = rememberTimePickerState(initialHour = time.hour, initialMinute = time.minute)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { TimePicker(state) },
        confirmButton = {
            TextButton(onClick = {
                onPick(LocalTime.of(state.hour, state.minute))
                onDismiss()
            }) { Text("Set") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
