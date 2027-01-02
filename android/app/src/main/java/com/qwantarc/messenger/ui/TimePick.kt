package com.qwantarc.messenger.ui

import android.content.Context
import android.text.format.DateFormat
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.WeekFields
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.roundToInt

// A time that's still to come, picked by sliding along its day: the sums and
// the words of it, without what's drawn (TimeCard.kt). The iPhone app has the
// same (TimePick.swift).

/**
 * The day and the time that are picked. The card draws itself from this, and
 * whoever opened the card only reads it once it's asked for: nothing around
 * the card is drawn again as it slides. It starts at [picked], or at nine on
 * the morning that comes next.
 */
internal class TimePick(picked: Long? = null, now: ZonedDateTime = ZonedDateTime.now()) {
    var day: LocalDate by mutableStateOf(now.toLocalDate())
        private set

    /** Minutes since midnight, by the clock. Only a time that was there before can be off the steps. */
    var minute: Int by mutableIntStateOf(9 * 60)
        private set

    var now: ZonedDateTime by mutableStateOf(now)
        private set

    /** The time of day to go back to, on a day where it's still to come. */
    private var kept: Int? = null

    init {
        val at = picked?.let { Instant.ofEpochMilli(it).atZone(now.zone) }
        if (at != null && at > now) {
            day = at.toLocalDate()
            minute = at.minuteOfDay
        } else if (now.minuteOfDay >= 5 * 60) {
            // After midnight, the next morning is still today's.
            day = today.plusDays(1)
        }
    }

    // ---- days ----

    val today: LocalDate get() = now.toLocalDate()

    /** The last day there is to pick. */
    val lastDay: LocalDate get() = today.plusDays(FURTHEST)

    /** The next days that have some time left, today included. */
    fun nextDays(count: Int): List<LocalDate> {
        val skipped = if (first(today) == null) 1L else 0L
        return List(count) { today.plusDays(it + skipped) }
    }

    /** Whether any of it is still to come, and not too far away. */
    fun has(day: LocalDate): Boolean = first(day) != null && day <= lastDay

    /** Another day, at the same time. Where that has passed, an hour from now. */
    fun choose(day: LocalDate) {
        val first = first(day) ?: return
        val wanted = kept ?: minute
        this.day = day
        if (wanted >= first) {
            minute = wanted
            kept = null
        } else {
            minute = up(now.minuteOfDay + 60).coerceAtMost(LAST)
            kept = wanted
        }
    }

    // ---- times ----

    /** The first time there is to pick on a day. Null once it's over. */
    fun first(day: LocalDate): Int? = when {
        day > today -> 0
        day < today -> null
        else -> up(now.minuteOfDay + 1).takeIf { it <= LAST }
    }

    /** The step nearest to where the needle is, out of those there are. */
    fun step(position: Float): Int = ((position / STEP).roundToInt() * STEP).coerceIn(first(day) ?: 0, LAST)

    /** It was slid here. */
    fun slide(minute: Int) {
        this.minute = minute
        kept = null
    }

    /** Time goes by while the card is open: what has passed can't stay picked. */
    fun passes(now: ZonedDateTime = ZonedDateTime.now()) {
        this.now = now
        val first = first(day)
        if (first == null) {
            day = today.plusDays(1)
            minute = kept ?: (9 * 60)
            kept = null
        } else if (minute < first) {
            minute = first
        }
    }

    /** The moment itself. Null if it has just passed: then the next one is picked, to be looked at before anything goes. */
    fun moment(now: ZonedDateTime = ZonedDateTime.now()): Long? {
        val at = at(minute)
        if (at > now) return at.toInstant().toEpochMilli()
        passes(now)
        return null
    }

    /** A time that the clocks skip is the next one there is. One that comes twice, as they go back, can be over once. */
    fun at(minute: Int): ZonedDateTime {
        val local = day.atTime(minute / 60, minute % 60)
        val skipped = now.zone.rules.getTransition(local)?.takeIf { it.isGap }
        val at = (skipped?.dateTimeAfter ?: local).atZone(now.zone)
        return if (at > now) at else at.withLaterOffsetAtOverlap()
    }

    // ---- words ----

    /** "tomorrow at 9:00 am", "on Sunday at 9:00 am", "on 14 January at 9:00 am". */
    val words: String
        get() {
            val on = when (ChronoUnit.DAYS.between(today, day)) {
                0L -> "today"
                1L -> "tomorrow"
                in 2L..6L -> "on " + day.format(DateTimeFormatter.ofPattern("EEEE"))
                else -> "on " + day.format(written(if (day.year == today.year) "dMMMM" else "dMMMMyyyy"))
            }
            return on + " at " + clockTime(at(minute))
        }

    /** For a chip: "Today", "Tomorrow", "Sun", "14 Jan". */
    fun name(day: LocalDate): String = when (ChronoUnit.DAYS.between(today, day)) {
        0L -> "Today"
        1L -> "Tomorrow"
        in 2L..6L -> day.format(DateTimeFormatter.ofPattern("EEE"))
        else -> day.format(written("dMMM"))
    }

    /** What the time at the needle looks like. */
    fun parts(minute: Int): TimeParts = TimeParts.of(clockTime(at(minute)))

    // ---- a month ----

    /** So many months on. Null where there's no day left to pick. */
    fun month(from: YearMonth, months: Long): YearMonth? =
        from.plusMonths(months).takeIf { it >= YearMonth.from(today) && it <= YearMonth.from(lastDay) }

    companion object {
        /** It slides in steps of this many minutes. */
        const val STEP = 5

        /** The last one of a day. */
        const val LAST = 24 * 60 - STEP

        /** As many days ahead as the core takes. */
        const val FURTHEST = 365L

        private fun up(minute: Int): Int = (minute + STEP - 1) / STEP * STEP

        private val ZonedDateTime.minuteOfDay: Int get() = hour * 60 + minute
    }
}

/** Its weeks, from the day they start on here. Null for a day of another month. */
internal fun YearMonth.weeks(start: DayOfWeek = weekStart()): List<List<LocalDate?>> {
    val skipped = (atDay(1).dayOfWeek.value - start.value + 7) % 7
    return (List(skipped) { null } + (1..lengthOfMonth()).map(::atDay)).chunked(7) { it + List(7 - it.size) { null } }
}

/** "January 2027". */
internal fun YearMonth.words(): String = format(written("MMMMyyyy"))

/** "Friday, 1 January": a day of it, for who can't see where it is. */
internal fun LocalDate.spoken(): String = format(written("EEEEdMMMM"))

/** "M", "T", "W" and so on, over the weeks. */
internal fun weekdays(start: DayOfWeek = weekStart()): List<String> =
    (0L..6L).map { start.plus(it).getDisplayName(TextStyle.NARROW_STANDALONE, Locale.getDefault()) }

private fun weekStart(): DayOfWeek = WeekFields.of(Locale.getDefault()).firstDayOfWeek

/**
 * The time in its parts, for "am" to be smaller than the rest. It comes before
 * the time in some languages, and with 24 hours there's none.
 */
internal data class TimeParts(val before: String?, val time: String, val after: String?) {
    companion object {
        fun of(words: String): TimeParts {
            val from = words.indexOfFirst(Char::isDigit)
            val to = words.indexOfLast(Char::isDigit) + 1
            if (from < 0) return TimeParts(null, words, null)
            fun side(part: String) = part.trim { it.isWhitespace() || it == '\u00A0' || it == '\u202F' }.ifEmpty { null }
            return TimeParts(side(words.substring(0, from)), words.substring(from, to), side(words.substring(to)))
        }
    }
}

// ---- how times are written ----

/**
 * Whether the phone is set to 24 hours: what Java writes goes by the language
 * only. Read again each time the app comes to the front.
 */
internal object HourCycle {
    var is24 by mutableStateOf(false)
        private set

    fun read(context: Context) {
        is24 = DateFormat.is24HourFormat(context)
    }
}

/** A day or a time written the way it is here: "14 January", or "January 14". */
private fun written(parts: String): DateTimeFormatter {
    val here = Locale.getDefault()
    return formats.getOrPut(here to parts) { DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(here, parts)) }
}

/** Android takes a while to look up how. */
private val formats = ConcurrentHashMap<Pair<Locale, String>, DateTimeFormatter>()

/** "12 Dec", or "Dec 12". */
internal fun shortDay(at: ZonedDateTime): String = at.format(written("dMMM"))

/** "9:00 AM" or "21:00", as the phone is set. */
internal fun hourAndMinute(at: ZonedDateTime): String = at.format(written(if (HourCycle.is24) "Hm" else "hm"))

/** The same, always in small letters. */
internal fun clockTime(at: ZonedDateTime): String = hourAndMinute(at).lowercase().replace('\u202F', '\u00A0')

/** "Today, 2:05 pm", "Tomorrow, 9:00 am", "Mon, 4 Jan, 9:00 am". */
internal fun dayAndTime(ms: Long, now: Long = System.currentTimeMillis()): String {
    val zone = ZoneId.systemDefault()
    val at = Instant.ofEpochMilli(ms).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val day = when (at.toLocalDate()) {
        today -> "Today"
        today.plusDays(1) -> "Tomorrow"
        today.minusDays(1) -> "Yesterday"
        else -> at.format(written(if (at.year == today.year) "EEEdMMM" else "dMMMyyyy"))
    }
    return day + ", " + clockTime(at)
}

/** The same in the middle of a sentence: "today, 2:05 pm". */
internal fun dayAndTimeWithin(ms: Long): String {
    val words = dayAndTime(ms)
    return if (listOf("Today", "Tomorrow", "Yesterday").any(words::startsWith)) words.replaceFirstChar(Char::lowercase) else words
}

/** A day that's said without its year could be taken for another one's. */
private const val FAR_AWAY = 330L

private fun day(ms: Long): ZonedDateTime = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault())

/**
 * Beside something in a list: "7:42 pm" today, "Yesterday", "12 Dec", and
 * "12 Dec 2025" for what's long ago. What stays on screen passes [LocalToday],
 * to be drawn again when that's over.
 */
internal fun listTime(ms: Long, today: LocalDate = LocalDate.now()): String {
    val at = day(ms)
    val days = ChronoUnit.DAYS.between(today, at.toLocalDate())
    return when {
        days == 0L -> clockTime(at)
        days == -1L -> "Yesterday"
        else -> at.format(written(if (abs(days) < FAR_AWAY) "dMMM" else "dMMMyyyy"))
    }
}

/** When something in a list was sent, where the month is clear: "21 November". */
internal fun sentDay(ms: Long): String = day(ms).format(written("dMMMM"))

/** Over what's due on a day: "Today", "Tomorrow", "Sunday", "14 January". */
internal fun dueDay(ms: Long, today: LocalDate = LocalDate.now()): String {
    val at = day(ms)
    val days = ChronoUnit.DAYS.between(today, at.toLocalDate())
    return when {
        days <= 0 -> "Today"
        days == 1L -> "Tomorrow"
        days < 7 -> at.format(DateTimeFormatter.ofPattern("EEEE"))
        else -> at.format(written(if (days < FAR_AWAY) "dMMMM" else "dMMMMyyyy"))
    }
}

/** When something became due: "since 6:00 pm", "since yesterday", "since Friday", "since 12 December". */
internal fun dueSince(ms: Long, today: LocalDate = LocalDate.now()): String {
    val at = day(ms)
    val days = ChronoUnit.DAYS.between(today, at.toLocalDate())
    return "since " + when {
        days >= 0 -> clockTime(at)
        days == -1L -> "yesterday"
        days > -7 -> at.format(DateTimeFormatter.ofPattern("EEEE"))
        else -> at.format(written(if (days > -FAR_AWAY) "dMMMM" else "dMMMMyyyy"))
    }
}

/** A month by its name, "December". Its year only where it would be taken for a later one. */
internal fun monthName(month: YearMonth, today: LocalDate = LocalDate.now()): Pair<String, String?> {
    val name = month.format(DateTimeFormatter.ofPattern("LLLL")).replaceFirstChar(Char::titlecase)
    return name to month.year.toString().takeIf { ChronoUnit.MONTHS.between(month, YearMonth.from(today)) >= 12 }
}

// ---- sliding ----

/**
 * Where a ruler is that's slid and let go: it nears where it comes to rest by
 * the same part of what's left in every moment. In minutes of the day, and
 * seconds of a clock that only runs on.
 */
internal class Glide(val from: Float, val to: Float, private val pace: Float = QUICK, private val since: Double = 0.0) {
    /** At rest. */
    constructor(position: Float) : this(position, position)

    val rests: Boolean = abs(from - to) < NOTHING

    fun position(now: Double): Float =
        if (rests) to else to + (from - to) * exp(-(now - since).coerceAtLeast(0.0) / pace).toFloat()

    fun isOver(now: Double): Boolean = rests || abs(position(now) - to) < NOTHING

    companion object {
        /** How long it takes for two thirds of the way, in seconds: rolling on after a flick, and going somewhere by itself. */
        const val ROLLING = 0.325f
        const val QUICK = 0.11f

        /** Too little to see. */
        private const val NOTHING = 0.15f

        /** Where it would come to rest by itself, let go at [speed] (a second). */
        fun rest(position: Float, speed: Float): Float = position + speed * ROLLING

        /** Dragged past the end it follows less and less. */
        fun held(position: Float, first: Float, last: Float): Float {
            fun past(by: Float) = 60 * (1 - 1 / (by * 0.55f / 60 + 1))
            return when {
                position < first -> first - past(first - position)
                position > last -> last + past(position - last)
                else -> position
            }
        }
    }
}
