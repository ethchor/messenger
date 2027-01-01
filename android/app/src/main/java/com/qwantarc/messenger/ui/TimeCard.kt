package com.qwantarc.messenger.ui

import android.app.Activity
import android.content.Context
import android.os.Build
import android.text.format.DateFormat
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.qwantarc.messenger.media.AttachmentTray
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Reminders
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.time.LocalDate
import java.time.YearMonth
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

// Picking a time that's still to come, as drawn: a black card with the next
// days, the time, and a ruler of the day that slides under a needle. It's
// under the text box for a message that goes out later, and at the bottom of
// the screen for a reminder. The sums are in TimePick.kt. The iPhone app has
// the same (TimeCard.swift).

/** What a time is picked for. */
internal enum class TimeFor {
    Sending, Reminding;

    /** What the button does: "Send tomorrow at 9:00 am". */
    fun words(pick: TimePick): String = (if (this == Sending) "Send " else "Remind me ") + pick.words
}

/** The card's own colours, in light mode too. */
private object Night {
    val text = Color(0xFFF3F2EE)
    val quiet = Color(0xFFA3A1A9)
    val chip = Color.White.copy(alpha = 0.08f)
    val line = Color(0xFF6D6B73)
    val hour = Color(0xFF8B8991)
}

/** A month is as tall as the time, the ruler and the button: the card stays as it is. */
private val BODY = 264.dp

/** What's in the card. Whoever shows it gives it its ground, [timeCardGround]. */
@Composable
internal fun TimeCard(
    pick: TimePick,
    use: TimeFor,
    modifier: Modifier = Modifier,
    canPick: Boolean = true,
    /** No reminder after all, for what has one. */
    onNone: (() -> Unit)? = null,
    onDone: (Long) -> Unit,
) {
    // A month to pick another day from, in place of the time.
    var showsMonth by remember(pick) { mutableStateOf(false) }
    val low = isLow()
    val note = timeNote(use)
    LaunchedEffect(pick) {
        while (true) {
            pick.passes()
            delay(10_000)
        }
    }
    val density = LocalDensity.current
    // Large text grows here only a little: there's no room for more.
    CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.2f))) {
        Column(
            modifier.fillMaxWidth().padding(top = if (low) 12.dp else 18.dp).semantics { paneTitle = if (use == TimeFor.Sending) "Send later" else "Remind me" },
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            // Beside the time where it's low, to leave the text box in sight.
            if (!low || showsMonth) DayChips(pick, showsMonth) { showsMonth = it }
            Crossfade(showsMonth, animationSpec = tween(280), label = "month") { month ->
                if (month) {
                    MonthPicker(pick, low) { showsMonth = false }
                } else {
                    Column {
                        Box {
                            SlidingTime(pick, low)
                            if (low) DayChips(pick, showsMonth, Modifier.padding(top = 6.dp, end = 150.dp), Alignment.CenterStart) { showsMonth = it }
                        }
                        Spacer(Modifier.height(if (low) 8.dp else 16.dp))
                        PickButton(use.words(pick), canPick, if (low) 48.dp else 54.dp) { pick.moment()?.let(onDone) }
                    }
                }
            }
            if (note != null && !(low && showsMonth)) NoteLine(note)
            if (onNone != null) {
                val source = remember { MutableInteractionSource() }
                Box(
                    Modifier.fillMaxWidth().height(44.dp).pressScale(source).clickable(source, indication = null, role = Role.Button, onClick = onNone),
                    contentAlignment = Alignment.Center,
                ) { Text("No reminder", fontSize = 15.sp, fontWeight = FontWeight.Medium, color = Night.quiet) }
            }
        }
    }
}

/** On its side, a phone has no height for a time this big. */
@Composable
private fun isLow() = LocalConfiguration.current.screenHeightDp < 480

private val CARD = RoundedCornerShape(36.dp)

/** The card's black, in light mode too, with a little light on its upper edge. */
private fun Modifier.timeCardGround(): Modifier = clip(CARD)
    .background(Brush.verticalGradient(0f to Color(0xFF1F1F23), 0.7f to Color(0xFF0E0E10)))
    .border(1.dp, Brush.verticalGradient(0f to Color.White.copy(alpha = 0.17f), 0.14f to Color.White.copy(alpha = 0.05f)), CARD)

@Composable
private fun PickButton(words: String, enabled: Boolean, height: Dp, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val style = TextStyle(fontSize = 17.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.01).em, color = Palette.Ink)
    BoxWithConstraints(
        Modifier.padding(horizontal = 14.dp).fillMaxWidth().height(height).pressScale(source).clip(CircleShape)
            .background(Palette.Marigold.copy(alpha = if (enabled) 1f else 0.45f))
            .clickable(source, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 18.dp),
        contentAlignment = Alignment.Center,
    ) {
        // A far day takes more words: they get smaller rather than cut.
        val wide = rememberTextMeasurer().measure(words, style, softWrap = false).size.width
        val fits = (constraints.maxWidth.toFloat() / wide.coerceAtLeast(1)).coerceIn(0.7f, 1f)
        Text(words, style = style, fontSize = style.fontSize * fits, maxLines = 1, softWrap = false)
    }
}

// ---- what there is to know about it ----

/** A line under the button. [action] are words in it to tap, which do something about it. */
private class TimeNote(val text: String, val action: String? = null, val onTap: () -> Unit = {})

/** One thing at a time, the one that matters most. */
@Composable
private fun timeNote(use: TimeFor): TimeNote? {
    val context = LocalContext.current
    // Again once one is back from Android's settings.
    var looks by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        looks++
        onPauseOrDispose {}
    }
    val sending = use == TimeFor.Sending
    return remember(use, looks) {
        when {
            !sending && !Notifier.allowed(context) -> TimeNote("Notifications are off for Qchat. It only goes to the top of your saved messages then.")
            !Reminders.isExact(context) ->
                TimeNote(if (sending) "It may go out up to an hour late." else "It may come up to an hour late.", "Allow exact times") { Reminders.askForExact(context) }
            sending && !kept(context).getBoolean(USED, false) -> TimeNote(SEND_LATER_NOTE)
            else -> null
        }
    }
}

/** The server can't keep a message for its time, as it can't read it. */
internal const val SEND_LATER_NOTE = "One of your devices has to be on then, and online."

/** That's said until a time was picked once. */
private const val USED = "sendLater.used"

private fun kept(context: Context) = context.getSharedPreferences("messenger.ui", Context.MODE_PRIVATE)

internal fun knowsSendLater(context: Context) = kept(context).edit().putBoolean(USED, true).apply()

@Composable
private fun NoteLine(note: TimeNote) {
    Text(
        buildAnnotatedString {
            append(note.text)
            if (note.action != null) {
                append(" ")
                withStyle(SpanStyle(color = Night.text, fontWeight = FontWeight.SemiBold)) { append(note.action) }
            }
        },
        fontSize = 13.sp, lineHeight = 18.sp, color = Night.quiet, textAlign = TextAlign.Center,
        modifier = Modifier.then(if (note.action == null) Modifier else Modifier.clickable(remember { MutableInteractionSource() }, indication = null, role = Role.Button, onClick = note.onTap))
            .padding(start = 24.dp, end = 24.dp, top = 10.dp),
    )
}

// ---- the day ----

/** The next days, and the way to all others. */
@Composable
private fun DayChips(pick: TimePick, showsMonth: Boolean, modifier: Modifier = Modifier, alignment: Alignment = Alignment.Center, onMonth: (Boolean) -> Unit) {
    val view = LocalView.current
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints(modifier.fillMaxWidth().padding(horizontal = 14.dp), contentAlignment = alignment) {
        val room = constraints.maxWidth
        fun fits(days: List<LocalDate>): Boolean {
            val words = days.sumOf { measurer.measure(pick.name(it), chipStyle(true), softWrap = false).size.width }
            return words + with(density) { (days.size * (2 * 13 + 7) + 36).dp.toPx() } <= room
        }
        // As many as there's room for: four on most phones.
        val rows = (4 downTo 1).map { days(pick, it) }
        val days = rows.firstOrNull(::fits) ?: rows.last()
        Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            days.forEach { day ->
                val on = day == pick.day
                Chip(on, 13.dp, Modifier.semantics { selected = on }, onClick = {
                    onMonth(false)
                    if (!on) view.tick()
                    pick.choose(day)
                }) { Text(pick.name(day), style = chipStyle(on), maxLines = 1, softWrap = false) }
            }
            Chip(false, 10.dp, Modifier.semantics { contentDescription = if (showsMonth) "Back to the time" else "Another day" }, onClick = { onMonth(!showsMonth) }) {
                val turned by animateFloatAsState(if (showsMonth) 180f else 0f, tween(280), label = "month")
                Icon(Glyphs.Down, contentDescription = null, tint = Night.text, modifier = Modifier.size(16.dp).rotate(turned))
            }
        }
    }
}

/** One from the month has a chip too, in place of the last. */
private fun days(pick: TimePick, most: Int): List<LocalDate> {
    val next = pick.nextDays(most)
    return if (pick.day in next) next else next.dropLast(1) + pick.day
}

private fun chipStyle(on: Boolean) =
    TextStyle(fontSize = 15.sp, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium, color = if (on) Palette.Ink else Night.text)

@Composable
private fun Chip(on: Boolean, side: Dp, modifier: Modifier, onClick: () -> Unit, content: @Composable () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier.height(34.dp).pressScale(source).clip(CircleShape).background(if (on) Night.text else Night.chip)
            .clickable(source, indication = null, role = Role.Button, onClick = onClick).padding(horizontal = side),
        contentAlignment = Alignment.Center,
    ) { content() }
}

/** A month in the card, to pick any day from: a year ahead is the furthest. */
@Composable
private fun MonthPicker(pick: TimePick, low: Boolean, onPicked: () -> Unit) {
    var month by remember { mutableStateOf(YearMonth.from(pick.day)) }
    fun turn(by: Long) {
        pick.month(month, by)?.let { month = it }
    }
    var across by remember { mutableFloatStateOf(0f) }
    val far = with(LocalDensity.current) { 36.dp.toPx() }
    Column(
        Modifier.fillMaxWidth().then(if (low) Modifier else Modifier.height(BODY))
            .draggable(
                rememberDraggableState { across += it },
                Orientation.Horizontal,
                onDragStarted = { across = 0f },
                onDragStopped = { if (abs(across) > far) turn(if (across < 0) 1 else -1) },
            )
            .padding(start = 14.dp, end = 14.dp, top = if (low) 4.dp else 10.dp),
    ) {
        Row(Modifier.height(if (low) 30.dp else 34.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            Text(month.words(), style = displayStyle(19.sp), color = Night.text, maxLines = 1, modifier = Modifier.weight(1f).padding(start = 9.dp).semantics { heading() })
            Turn(Glyphs.Back, "The month before", pick.month(month, -1) != null, low) { turn(-1) }
            Turn(Glyphs.Forward, "The next month", pick.month(month, 1) != null, low) { turn(1) }
        }
        Row(Modifier.height(if (low) 16.dp else 22.dp).clearAndSetSemantics {}, verticalAlignment = Alignment.CenterVertically) {
            weekdays().forEach {
                Text(it, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Night.quiet, textAlign = TextAlign.Center, modifier = Modifier.weight(1f))
            }
        }
        val aside = with(LocalDensity.current) { 30.dp.roundToPx() }
        AnimatedContent(
            month,
            transitionSpec = {
                // From the side it was turned to.
                val onward = if (targetState > initialState) 1 else -1
                (slideInHorizontally(tween(280)) { onward * aside } + fadeIn(tween(280)))
                    .togetherWith(slideOutHorizontally(tween(280)) { -onward * aside } + fadeOut(tween(160)))
            },
            label = "month",
        ) { shown ->
            Column {
                shown.weeks().forEach { week ->
                    Row(Modifier.height(if (low) 23.dp else 33.dp)) {
                        week.forEach { day ->
                            if (day == null) Spacer(Modifier.weight(1f)) else MonthDay(pick, day, low) {
                                pick.choose(day)
                                onPicked()
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RowScope.MonthDay(pick: TimePick, day: LocalDate, low: Boolean, onPick: () -> Unit) {
    val on = day == pick.day
    val can = pick.has(day)
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier.weight(1f).height(if (low) 23.dp else 33.dp).pressScale(source).alpha(if (can) 1f else 0.28f)
            .clickable(source, indication = null, enabled = can, role = Role.Button, onClick = onPick)
            .semantics { selected = on },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(42.dp, if (low) 22.dp else 31.dp).clip(CircleShape).background(if (on) Night.text else Color.Transparent), contentAlignment = Alignment.Center) {
            Text(
                "${day.dayOfMonth}", fontSize = if (low) 14.sp else 16.sp, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                style = TextStyle(fontFeatureSettings = "tnum"),
                color = if (on) Palette.Ink else if (day == pick.today) Palette.Marigold else Night.text,
                modifier = Modifier.semantics { contentDescription = day.spoken() },
            )
        }
    }
}

@Composable
private fun Turn(icon: ImageVector, label: String, can: Boolean, low: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier.size(34.dp, if (low) 28.dp else 34.dp).pressScale(source).alpha(if (can) 1f else 0.35f).clip(CircleShape).background(Night.chip)
            .clickable(source, indication = null, enabled = can, role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = Night.text, modifier = Modifier.size(15.dp)) }
}

// ---- the time ----

/** Where the ruler is, and how it gets on: under a finger, or by itself. */
private class Slide(private val pick: TimePick) {
    /** Not moved while it's held: then it's wherever the finger is. */
    var glide by mutableStateOf(Glide(pick.minute.toFloat()))
        private set

    /** What's at the needle just now, in minutes of the day. */
    var position by mutableFloatStateOf(pick.minute.toFloat())
        private set
    var held by mutableStateOf(false)
        private set

    /** It slides under a finger, or on from one: then it ticks. */
    private var byHand = false

    /** Where the finger is, which can be past the day's end. */
    private var finger = 0f

    /** A line of the ruler has gone by; an hour's counts more. */
    var onLine: (Boolean) -> Unit = {}

    /** The time that goes by. At rest, the very one that's picked. */
    val minute: Int get() = if (glide.rests && !held) pick.minute else pick.step(position)

    fun grab() {
        if (held) return
        held = true
        finger = position
        glide = Glide(position)
    }

    fun drag(minutes: Float) {
        // The first of it can come before it's said to have started.
        grab()
        byHand = true
        finger += minutes
        move(Glide.held(finger, (pick.first(pick.day) ?: 0).toFloat(), TimePick.LAST.toFloat()))
        pick.slide(pick.step(finger))
    }

    /** It rolls on, and comes to rest at a time there is to pick. */
    fun letGo(speed: Float) {
        held = false
        val rolls = abs(speed) > 60
        go(pick.step(Glide.rest(position, if (rolls) speed else 0f)), if (rolls) Glide.ROLLING else Glide.QUICK)
    }

    /** To a time that wasn't slid to. */
    fun goTo(minute: Int) {
        byHand = false
        go(minute, Glide.QUICK)
    }

    private fun go(minute: Int, pace: Float) {
        glide = Glide(position, minute.toFloat(), pace, System.nanoTime() / 1e9)
        pick.slide(minute)
    }

    /** With the screen's frames, until it rests. */
    suspend fun run() {
        while (!glide.rests) {
            withFrameNanos { frame ->
                val now = frame / 1e9
                if (glide.isOver(now)) glide = Glide(glide.to)
                move(glide.position(now))
            }
        }
    }

    private fun move(to: Float) {
        val (before, line) = lineAt(position) to lineAt(to)
        position = to
        if (byHand && before != line) onLine(max(before, line) % 6 == 0)
    }

    private fun lineAt(position: Float) = floor(position / 10).toInt()
}

/** The time, and the day's ruler under it. Dragging anywhere on them slides it. */
@Composable
private fun SlidingTime(pick: TimePick, low: Boolean) {
    val view = LocalView.current
    val slide = remember(pick) { Slide(pick) }
    val hour = with(LocalDensity.current) { AN_HOUR.toPx() }
    val minute by remember(slide) { derivedStateOf { slide.minute } }
    slide.onLine = { view.tick(hour = it) }
    LaunchedEffect(slide, slide.glide) { slide.run() }
    // Another day may have had to change it, or time did.
    LaunchedEffect(slide, pick.minute) { if (!slide.held && slide.glide.to != pick.minute.toFloat()) slide.goTo(pick.minute) }
    fun step(minutes: Int): Boolean {
        slide.goTo(pick.step((pick.minute + minutes).toFloat()))
        return true
    }
    Column(
        Modifier.fillMaxWidth()
            // Not the way back, from the edges of the screen.
            .systemGestureExclusion()
            .draggable(
                rememberDraggableState { slide.drag(-it / hour * 60) },
                Orientation.Horizontal,
                // A touch stops it while it rolls.
                startDragImmediately = !slide.glide.rests,
                onDragStarted = { slide.grab() },
                onDragStopped = { slide.letGo(-it / hour * 60) },
            )
            .pointerInput(slide, hour) {
                // A tap on the ruler: to what's there.
                detectTapGestures { at ->
                    if (at.y > size.height - 76.dp.toPx()) slide.goTo(pick.step(slide.position + (at.x - size.width / 2f) / hour * 60))
                }
            }
            .clearAndSetSemantics {
                contentDescription = "Time"
                stateDescription = pick.words
                // TalkBack goes a quarter of an hour at a time.
                progressBarRangeInfo = ProgressBarRangeInfo(pick.minute.toFloat(), 0f..1440f, steps = 95)
                setProgress {
                    slide.goTo(pick.step(it))
                    true
                }
                customActions = listOf(
                    CustomAccessibilityAction("An hour later") { step(60) }, CustomAccessibilityAction("An hour earlier") { step(-60) },
                    CustomAccessibilityAction("Five minutes later") { step(5) }, CustomAccessibilityAction("Five minutes earlier") { step(-5) },
                )
            },
    ) {
        if (!low) Spacer(Modifier.height(22.dp))
        BigTime(pick, minute, if (low) 46.dp else 88.dp, if (low) Alignment.End else Alignment.CenterHorizontally, Modifier.padding(end = if (low) 20.dp else 0.dp))
        Spacer(Modifier.height(if (low) 4.dp else 14.dp))
        DayRuler(slide, first = pick.first(pick.day) ?: 0)
    }
}

/** "9:00", large, with a small "am" beside it. */
@Composable
private fun BigTime(pick: TimePick, minute: Int, size: Dp, alignment: Alignment.Horizontal, modifier: Modifier) {
    val parts = pick.parts(minute)
    val other = pick.parts((minute + 720) % 1440)
    // As large as it's drawn, whatever size text is.
    val style = with(LocalDensity.current) { displayStyle(size.toSp()).copy(letterSpacing = (-0.055).em, fontFeatureSettings = "tnum", color = Night.text) }
    Row(
        modifier.fillMaxWidth().height(size).wrapContentHeight(unbounded = true),
        horizontalArrangement = Arrangement.spacedBy(size * 0.1f, alignment),
    ) {
        if (parts.before != null) HalfOfDay(parts.before, other.before, style)
        Text(parts.time, style = style, maxLines = 1, softWrap = false, modifier = Modifier.alignByBaseline())
        if (parts.after != null) HalfOfDay(parts.after, other.after, style)
    }
}

/** "am": as wide as the other half of the day's, for the time to stay in place. */
@Composable
private fun RowScope.HalfOfDay(words: String, other: String?, beside: TextStyle) {
    val style = beside.copy(fontSize = beside.fontSize * 0.295f, lineHeight = beside.fontSize * 0.32f, letterSpacing = (-0.02).em, color = Night.quiet)
    Box(Modifier.alignByBaseline()) {
        Text(other.orEmpty(), style = style, maxLines = 1, softWrap = false, modifier = Modifier.alpha(0f))
        Text(words, style = style, maxLines = 1, softWrap = false)
    }
}

/** The width of an hour on the ruler. */
private val AN_HOUR = 35.82.dp

/** A day from midnight to midnight, what's picked at the needle in the middle. What's before [first] has passed. */
@Composable
private fun DayRuler(slide: Slide, first: Int) {
    val twelve = !HourCycle.is24
    val measurer = rememberTextMeasurer(cacheSize = 0)
    val density = LocalDensity.current
    val names = remember(twelve, density) {
        (0..24).map { hour -> measurer.measure("${if (twelve) (hour + 11) % 12 + 1 else hour % 24}", TextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium)) }
    }
    Box(
        Modifier.fillMaxWidth().height(70.dp).drawWithContent {
            drawContent()
            needle()
        },
    ) {
        // The lines fade out to both sides.
        Canvas(
            Modifier.fillMaxSize().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
                drawContent()
                drawRect(Brush.horizontalGradient(0f to Color.Transparent, 0.22f to Color.Black, 0.78f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
            },
        ) {
            val position = slide.position
            val hour = AN_HOUR.toPx()
            val middle = size.width / 2
            val around = middle / hour * 60 + 30
            val from = max(0, ceil((position - around) / 10).toInt())
            val to = min(24 * 6, floor((position + around) / 10).toInt())
            for (line in from..to) {
                val x = middle + (line * 10 - position) / 60 * hour
                val light = if (line * 10 < first) 0.35f else 1f
                val tall = if (line % 6 == 0) 26.dp else if (line % 3 == 0) 18.dp else 11.dp
                drawRoundRect(
                    if (line % 6 == 0) Night.text else Night.line, Offset(x - 1.dp.toPx(), 10.dp.toPx()), Size(2.dp.toPx(), tall.toPx()),
                    CornerRadius(1.dp.toPx()), alpha = light,
                )
                if (line % 6 != 0) continue
                val name = names[line / 6]
                val at = Offset(x - name.size.width / 2f, 62.dp.toPx() - name.firstBaseline)
                drawText(name, Night.hour, at, alpha = light)
                // Brighter the nearer it is to the needle.
                val near = 1 - abs(x - middle) / (hour / 2)
                if (near > 0) drawText(name, Night.text, at, alpha = near)
            }
        }
    }
}

/** What the time is read at, with a glow around it. */
private fun DrawScope.needle() {
    fun bar(out: Dp, alpha: Float) = drawRoundRect(
        Palette.Marigold, Offset(size.width / 2 - (2.dp + out).toPx(), -out.toPx()), Size((4.dp + out * 2).toPx(), (44.dp + out * 2).toPx()),
        CornerRadius((2.dp + out).toPx()), alpha = alpha,
    )
    // Rings that add up to a blur of 18.
    fun glow(out: Int) = 0.105f * exp(-(out + 2) * (out + 2) / 162f)
    for (out in 2..26 step 2) bar(out.dp, glow(out - 2) - glow(out))
    bar(0.dp, 1f)
}

/** A light tick, as something goes by under a finger. */
internal fun View.tick(hour: Boolean = false) {
    val frequent = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
    performHapticFeedback(
        when {
            !frequent -> HapticFeedbackConstants.CLOCK_TICK
            hour -> HapticFeedbackConstants.SEGMENT_TICK
            else -> HapticFeedbackConstants.SEGMENT_FREQUENT_TICK
        },
    )
}

// ---- where it is ----

/**
 * The card for a chat's or a thread's composer, where the keyboard would be:
 * the composer sits on it (CardRoom). Both read how tall it is from the tray,
 * so they move as one.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun BoxScope.ComposerTimeCard(tray: AttachmentTray, canPick: Boolean, onPick: (Long) -> Unit) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val keyboard = WindowInsets.ime
    val coming = WindowInsets.imeAnimationTarget
    val bars = WindowInsets.navigationBars
    val height = tray.timeHeight
    // What it shows, while it goes away too.
    var last by remember { mutableStateOf<TimePick?>(null) }
    var tall by remember { mutableIntStateOf(0) }
    LaunchedEffect(tray, tray.showsTime, tray.givesWay) {
        /** Where the text box is without this card: on the keyboard, or on the other card. */
        fun without() = max(max(keyboard.getBottom(density), bars.getBottom(density)).toFloat(), tray.cardHeight)
        when {
            tray.showsTime -> {
                last = tray.time
                height.snapTo(max(height.value, without()))
                snapshotFlow { tall }.collectLatest { if (it > 0) height.animateTo(it.toFloat(), tween(300)) }
            }
            tray.givesWay -> {
                withTimeoutOrNull(600) {
                    if (tray.panel != null) {
                        // The other card comes up behind this one.
                        snapshotFlow { tray.cardHeight }.first { it > 0 }
                    } else {
                        // The keyboard comes up over it, and then it's gone.
                        val upTo = snapshotFlow { coming.getBottom(density) }.first { it > bars.getBottom(density) }
                        if (upTo < height.value) launch { height.animateTo(upTo.toFloat(), tween(280)) }
                        snapshotFlow { without() >= height.value - 1 }.first { it }
                        height.snapTo(0f)
                    }
                }
                tray.givesWay = false
            }
            else -> {
                if (last != null) height.animateTo(0f, tween(260)) else height.snapTo(0f)
                last = null
            }
        }
    }
    // Not when Android only builds the page again, as for dark mode.
    DisposableEffect(tray) { onDispose { if ((context as? Activity)?.isChangingConfigurations != true) tray.close() } }
    val pick = tray.time.takeIf { tray.showsTime } ?: last ?: return

    BackHandler(tray.showsTime) { tray.close() }
    val flick = with(density) { 350.dp.toPx() }
    val far = with(density) { 90.dp.toPx() }
    Layout(
        modifier = Modifier.matchParentSize(),
        content = {
            TimeCardAtTheBottom(
                // Pulled down, the text box goes along.
                Modifier.draggable(
                    rememberDraggableState { by ->
                        scope.launch(start = CoroutineStart.UNDISPATCHED) { height.snapTo((height.value - by).coerceIn(0f, tall.toFloat())) }
                    },
                    Orientation.Vertical,
                    enabled = tray.showsTime,
                    onDragStopped = { speed ->
                        if (speed > flick || (height.value < tall - far && speed > -flick)) tray.close()
                        else scope.launch { height.animateTo(tall.toFloat(), tween(260)) }
                    },
                ),
            ) { inside ->
                TimeCard(pick, TimeFor.Sending, inside, canPick) { at ->
                    knowsSendLater(context)
                    tray.close()
                    onPick(at)
                }
            }
        },
    ) { parts, limits ->
        val card = parts.first().measure(Constraints(maxWidth = limits.maxWidth, maxHeight = limits.maxHeight))
        tall = card.height
        layout(limits.maxWidth, limits.maxHeight) {
            val top = limits.maxHeight - max(keyboard.getBottom(this@Layout).toFloat(), height.value)
            card.place((limits.maxWidth - card.width) / 2, top.roundToInt())
        }
    }
}

/**
 * The same card at the bottom of the screen, for a reminder, or another time
 * for a message. [onNone]: no reminder after all.
 */
@Composable
internal fun TimeSheet(use: TimeFor, picked: Long? = null, onNone: (() -> Unit)? = null, onPick: (Long) -> Unit, onDismiss: () -> Unit) {
    val pick = remember { TimePick(picked) }
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    var leaving by remember { mutableStateOf(false) }
    // How much of it is there, 0 to 1.
    val up = remember { Animatable(0f) }
    var tall by remember { mutableIntStateOf(0) }
    val gone by rememberUpdatedState(onDismiss)
    LaunchedEffect(leaving) {
        up.animateTo(if (leaving) 0f else 1f, tween(if (leaving) 220 else 300))
        if (leaving) gone()
    }
    fun leave(then: () -> Unit = {}) {
        if (leaving) return
        leaving = true
        then()
    }
    ScreenDialog({ leave() }, lightBottom = false) {
        Box(
            Modifier.fillMaxSize().drawBehind { drawRect(Color.Black, alpha = 0.32f * up.value) }
                .clickable(remember { MutableInteractionSource() }, indication = null, onClickLabel = "Cancel") { leave() },
            contentAlignment = Alignment.BottomCenter,
        ) {
            val flick = with(density) { 350.dp.toPx() }
            TimeCardAtTheBottom(
                Modifier.draggable(
                    rememberDraggableState { by ->
                        scope.launch(start = CoroutineStart.UNDISPATCHED) { if (tall > 0) up.snapTo((up.value - by / tall).coerceIn(0f, 1f)) }
                    },
                    Orientation.Vertical,
                    enabled = !leaving,
                    onDragStopped = { speed -> if (speed > flick || (up.value < 0.72f && speed > -flick)) leave() else scope.launch { up.animateTo(1f, tween(260)) } },
                ),
                Modifier.layout { card, limits ->
                    val placed = card.measure(limits)
                    tall = placed.height
                    layout(placed.width, placed.height) { placed.place(0, ((1 - up.value) * placed.height).roundToInt()) }
                },
            ) { inside ->
                TimeCard(pick, use, inside, onNone = onNone?.let { none -> { leave(none) } }) { at -> leave { onPick(at) } }
            }
        }
    }
}

/**
 * The card with its margins. It's down at the very edge of the screen, under
 * the line that Android has there for its gestures; over buttons it stays clear
 * of them.
 */
@Composable
private fun TimeCardAtTheBottom(onCard: Modifier, modifier: Modifier = Modifier, card: @Composable (Modifier) -> Unit) {
    val bar = with(LocalDensity.current) { WindowInsets.navigationBars.getBottom(this).toDp() }
    val buttons = bar >= 40.dp
    Box(
        modifier.windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Horizontal))
            .padding(start = 8.dp, end = 8.dp, top = 4.dp, bottom = if (buttons) bar + 8.dp else 8.dp)
            .widthIn(max = if (isLow()) 560.dp else 440.dp),
    ) {
        // A tap beside what's in it is no tap on what's behind it.
        Box(Modifier.timeCardGround().then(onCard).pointerInput(Unit) { detectTapGestures {} }) {
            card(Modifier.padding(bottom = if (buttons) 14.dp else maxOf(14.dp, bar - 8.dp)))
        }
    }
}
