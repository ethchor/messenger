package com.qwantarc.messenger.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Reminders
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters

// Picking a time that's still to come: for a message that goes out later, and
// for a reminder.

/** What a time is picked for. */
internal enum class TimeFor { Sending, Reminding }

/** A time to pick with one tap. */
internal class TimeIdea(val title: String, val at: ZonedDateTime) {
    val ms: Long get() = at.toInstant().toEpochMilli()
}

/** Times worth offering at [now]: soon, this evening, and the next mornings. */
internal fun timeIdeas(use: TimeFor, now: ZonedDateTime = ZonedDateTime.now()): List<TimeIdea> = buildList {
    val today = now.truncatedTo(ChronoUnit.DAYS)
    if (use == TimeFor.Reminding) add(TimeIdea("In 20 minutes", now.plusMinutes(20)))
    add(TimeIdea("In an hour", now.plusHours(1)))
    if (use == TimeFor.Reminding) add(TimeIdea("In 3 hours", now.plusHours(3)))
    if (now.hour < 17) add(TimeIdea("This evening", today.withHour(18)))
    // After midnight, "tomorrow" is still the morning that comes.
    if (now.hour < 5) add(TimeIdea("This morning", today.withHour(9))) else add(TimeIdea("Tomorrow morning", today.plusDays(1).withHour(9)))
    val monday = today.with(TemporalAdjusters.next(DayOfWeek.MONDAY)).withHour(9)
    if (now.dayOfWeek != DayOfWeek.SUNDAY) add(TimeIdea("Monday morning", monday))
}.sortedBy { it.at }

/** "Today, 14:05", "Tomorrow, 9:00", "Mon 4 Jan, 9:00". */
internal fun dayAndTime(ms: Long, now: Long = System.currentTimeMillis()): String {
    val zone = ZoneId.systemDefault()
    val at = Instant.ofEpochMilli(ms).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val day = when (at.toLocalDate()) {
        today -> "Today"
        today.plusDays(1) -> "Tomorrow"
        today.minusDays(1) -> "Yesterday"
        else -> at.format(DateTimeFormatter.ofPattern(if (at.year == today.year) "EEE d MMM" else "d MMM yyyy"))
    }
    return "$day, " + at.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT))
}

/** The same in the middle of a sentence: "today, 14:05". */
internal fun dayAndTimeWithin(ms: Long): String = dayAndTime(ms).replaceFirstChar { if (ms < soon()) it.lowercase() else it.toString() }

/** Until then a day has a name of its own, not a date. */
private fun soon(): Long = LocalDate.now().plusDays(2).atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli()

/** The furthest ahead a time can be, in days. */
private const val FURTHEST = 365L

/** Asks when: a few times to tap, or a day and a time of one's own. [onNone]: no reminder after all. */
@Composable
internal fun WhenSheet(title: String, use: TimeFor, picked: Long? = null, onNone: (() -> Unit)? = null, onPick: (Long) -> Unit, onDismiss: () -> Unit) {
    val t = tones()
    val context = LocalContext.current
    val ideas = remember { timeIdeas(use) }
    var own by rememberSaveable { mutableStateOf(picked != null) }
    var at by rememberSaveable { mutableLongStateOf(picked?.takeIf { it > System.currentTimeMillis() } ?: (System.currentTimeMillis() + 60 * 60 * 1000)) }
    var pickingDay by remember { mutableStateOf(false) }
    var pickingTime by remember { mutableStateOf(false) }
    val then = Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault())
    val now = everyMinute()
    val problem = when {
        at <= now -> "Pick a time that's still to come."
        at > now + FURTHEST * 24 * 60 * 60 * 1000 -> "A year ahead is the furthest."
        else -> null
    }

    fun pick(ms: Long) {
        onDismiss()
        onPick(ms)
    }

    BottomSheet(title, close = "Cancel", onDismiss) {
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            KitCard(radius = 24.dp) {
                ideas.forEach { idea ->
                    KitRow(idea.title, modifier = Modifier.clickable(role = Role.Button) { pick(idea.ms) }) { KitValueText(dayAndTime(idea.ms)) }
                }
                if (onNone != null) {
                    KitRow("No reminder", modifier = Modifier.clickable(role = Role.Button) {
                        onDismiss()
                        onNone()
                    })
                }
                if (!own) KitRow("Pick a day and time", modifier = Modifier.clickable(role = Role.Button) { own = true }) { KitChevron() }
            }
            if (own) {
                KitLabel("Your own time")
                KitCard(radius = 24.dp) {
                    KitRow("At") {
                        PickedValue(then.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)), "Pick another day") { pickingDay = true }
                        PickedValue(then.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)), "Pick another time") { pickingTime = true }
                    }
                }
                if (problem != null) KitFoot(problem, color = t.danger)
                BigButton(if (use == TimeFor.Sending) "Send then" else "Remind me then", enabled = problem == null) { pick(at) }
            }
            if (!Reminders.isExact(context)) {
                KitCard(radius = 24.dp) {
                    KitRow(
                        "Allow exact times",
                        hint = "Without it, Android may be up to an hour late while Qchat is closed.",
                        modifier = Modifier.clickable(role = Role.Button) { Reminders.askForExact(context) },
                    ) { KitChevron() }
                }
            }
            if (use == TimeFor.Reminding && !Notifier.allowed(context)) {
                KitFoot("Android doesn't let Qchat show notifications. The message still goes to the top of your saved ones then.")
            }
            if (use == TimeFor.Sending) {
                KitFoot("One of your devices has to be on then, and online. The server can't keep a message for you, as it can't read it.")
            }
        }
    }

    if (pickingDay) PickDay(then.toLocalDate(), onDismiss = { pickingDay = false }) { at = then.with(it).toInstant().toEpochMilli() }
    if (pickingTime) {
        PickTime(then.toLocalTime(), title = "At", onDismiss = { pickingTime = false }) {
            at = then.with(it).toInstant().toEpochMilli()
        }
    }
}

/** A sheet from the bottom with a title and something to close it with. */
@Composable
internal fun BottomSheet(title: String, close: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val t = tones()
    ScreenDialog(onDismiss) {
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.32f))
                .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }, onClick = onDismiss),
        ) {
            Column(
                Modifier.align(Alignment.BottomCenter).statusBarsPadding().fillMaxWidth()
                    .clip(RoundedCornerShape(topStart = 30.dp, topEnd = 30.dp)).background(t.home)
                    .clickable(indication = null, interactionSource = remember { MutableInteractionSource() }) {}
                    .navigationBarsPadding().imePadding().padding(top = 10.dp, bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(Modifier.align(Alignment.CenterHorizontally).size(40.dp, 5.dp).clip(CircleShape).background(t.line))
                Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(title, style = displayStyle(22.sp), color = t.text, modifier = Modifier.weight(1f).semantics { heading() })
                    Text(
                        close, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = t.secondary,
                        modifier = Modifier.clip(CircleShape).clickable(role = Role.Button, onClick = onDismiss).padding(horizontal = 12.dp, vertical = 8.dp),
                    )
                }
                content()
            }
        }
    }
}
