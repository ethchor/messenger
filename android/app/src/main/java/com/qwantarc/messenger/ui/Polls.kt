package com.qwantarc.messenger.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.core.MessageView
import com.qwantarc.messenger.core.PollOption
import com.qwantarc.messenger.core.PollView
import com.qwantarc.messenger.core.pollLimits
import kotlinx.coroutines.launch

// Polls: the card in a message's bubble, who chose what, and the form that
// makes one. The iPhone app has the same (Polls.swift).

/** How wide a poll's bubble may be: wider than words. */
internal val PollWidth = 318.dp

/** What one can do with the polls in a chat. */
internal class PollActions(
    /** Our own username. */
    val me: String,
    /** Votes for the answers at these places in a message's poll; back when that's done. */
    val vote: suspend (MessageView, List<Int>) -> Unit,
    val close: (MessageView) -> Unit,
)

/** What a poll is drawn in, on its bubble. */
internal class PollColors(
    /** The bubble, and the words on it. */
    val ground: Color,
    val words: Color,
    outgoing: Boolean,
) {
    /**
     * Our own choice, and the words on that: marigold on others' bubbles. Ours
     * may be marigold itself, so there the two change places.
     */
    val ours = if (outgoing) words else Palette.Marigold
    val onOurs = if (outgoing) ground else Palette.Ink
}

/**
 * A poll in its bubble: what it asks, and each answer filling up with the
 * share of people who chose it. A tap on an answer votes for it, and another
 * takes that back.
 */
@Composable
internal fun PollCard(
    poll: PollView,
    message: MessageView,
    colors: PollColors,
    pressed: PressedLink,
    /** Null where one can't vote. */
    actions: PollActions?,
    onLongPress: () -> Unit,
    modifier: Modifier = Modifier,
    /** Only the first so many answers, where there's no room for all: then it's only looked at. */
    most: Int? = null,
    /** The message's time, beside how many voted. */
    foot: @Composable () -> Unit,
) {
    // What we chose just now, until the chat has it. Someone else's vote
    // coming in meanwhile doesn't undo it.
    var chosen by remember(message.id) { mutableStateOf<List<Int>?>(null) }
    var showsVotes by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val me = actions?.me.orEmpty()
    val shown = chosen?.let { poll.choosing(it, me) } ?: poll
    val quiet = colors.words.copy(alpha = 0.7f)

    fun vote(place: Int) {
        val before = shown.options.indices.filter { shown.options[it].mine }
        val choices = when {
            place in before -> before - place
            poll.multiple -> before + place
            else -> listOf(place)
        }
        chosen = choices
        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        scope.launch {
            actions?.vote?.invoke(message, choices)
            if (chosen == choices) chosen = null
        }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.padding(start = 4.dp, end = 4.dp, bottom = 3.dp), verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Question(poll, colors.words, pressed)
            if (poll.closed || poll.multiple) {
                Text(if (poll.closed) "This poll is closed" else "Choose one or more", color = quiet, fontSize = 13.sp, lineHeight = 17.sp)
            }
        }
        shown.options.take(most ?: shown.options.size).forEachIndexed { place, option ->
            Answer(
                option,
                share = option.voters.size / maxOf(1, shown.voters.toInt()).toFloat(),
                faces = option.voters.filter { it != me }.take(3),
                colors = colors,
                role = if (poll.multiple) Role.Checkbox else Role.RadioButton,
                onLongPress = onLongPress,
                onVote = if (actions == null || most != null || poll.closed) null else ({ vote(place) }),
            )
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            val small = MaterialTheme.typography.labelSmall
            val voters = shown.voters.toInt()
            when {
                most != null && shown.options.size > most -> Text("And ${shown.options.size - most} more", style = small, color = quiet)
                voters == 0 -> Text("No votes yet", style = small, color = quiet)
                else -> Text(
                    if (poll.multiple) "$voters voted" else if (voters == 1) "1 vote" else "$voters votes",
                    style = small, color = quiet,
                    modifier = Modifier.clip(RoundedCornerShape(6.dp))
                        .clickable(enabled = most == null, onClickLabel = "Show who chose what", role = Role.Button) { showsVotes = true }
                        .padding(vertical = 5.dp).padding(end = 24.dp),
                )
            }
            Spacer(Modifier.weight(1f))
            foot()
        }
    }

    if (showsVotes) PollVotes(poll, me) { showsVotes = false }
}

@Composable
private fun Question(poll: PollView, color: Color, pressed: PressedLink, modifier: Modifier = Modifier) {
    ProvideTextStyle(LocalTextStyle.current.copy(fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold)) {
        MessageParts(poll.question, poll.questionBlocks, color, pressed, modifier)
    }
}

/** The poll with these answers chosen by us, in place of what we chose before. */
private fun PollView.choosing(places: List<Int>, me: String): PollView {
    val voted = options.any { it.mine }
    val votes = places.isNotEmpty()
    return copy(
        options = options.mapIndexed { place, option ->
            val mine = place in places
            when {
                mine == option.mine -> option
                mine -> option.copy(mine = true, voters = option.voters + me)
                else -> option.copy(mine = false, voters = option.voters - me)
            }
        },
        voters = if (voted == votes) voters else if (votes) voters + 1u else voters - 1u,
    )
}

/** One answer: a pill that fills from the left. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Answer(
    option: PollOption,
    /** How much of it is full, of 1. */
    share: Float,
    faces: List<String>,
    colors: PollColors,
    role: Role,
    onLongPress: () -> Unit,
    onVote: (() -> Unit)?,
) {
    val votes = option.voters.size
    val still = reduceMotion()
    val full by animateFloatAsState(share, if (still) snap() else spring(dampingRatio = 0.8f, stiffness = 220f), label = "full")
    val ours by animateFloatAsState(if (option.mine) 1f else 0f, tween(180), label = "ours")
    Box(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(23.dp))
            .background(colors.words.copy(alpha = 0.09f))
            .then(if (onVote == null) Modifier else Modifier.combinedClickable(role = role, onLongClick = onLongPress, onClick = onVote))
            .semantics(mergeDescendants = true) {
                contentDescription = option.text
                stateDescription = if (votes == 1) "1 vote" else "$votes votes"
                selected = option.mine
            },
    ) {
        Box(Modifier.matchParentSize().filled { full }.background(colors.words.copy(alpha = 0.2f * (1f - ours))))
        AnswerRow(option, faces, colors.words, colors.ground)
        // Our own choice: the same once more in its colours, as far as it is
        // full. So the words change colour where it ends.
        if (ours > 0f) {
            Box(Modifier.matchParentSize().graphicsLayer { alpha = ours }.filled { full }.background(colors.ours), contentAlignment = Alignment.Center) {
                AnswerRow(option, faces, colors.onOurs, colors.ours)
            }
        }
    }
}

@Composable
private fun AnswerRow(option: PollOption, faces: List<String>, words: Color, ground: Color) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 46.dp).padding(start = if (option.mine) 9.dp else 16.dp, end = 13.dp, top = 8.dp, bottom = 8.dp)
            .clearAndSetSemantics {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        if (option.mine) Icon(Glyphs.Checked, contentDescription = null, tint = words, modifier = Modifier.size(25.dp))
        Text(option.text, color = words, fontSize = 16.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
        if (faces.isNotEmpty()) {
            Row(horizontalArrangement = Arrangement.spacedBy((-11).dp)) {
                faces.forEach { name -> Box(Modifier.background(ground, CircleShape).padding(2.dp)) { Avatar(name, size = 26) } }
            }
        }
        Text(
            "${option.voters.size}", color = words, fontSize = 15.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(min = 12.dp),
        )
    }
}

/** Shows only as much of something as is full, of 1. */
private fun Modifier.filled(share: () -> Float) = graphicsLayer {
    shape = Filled(share())
    clip = true
}

/** The left end of a pill, at least as wide as it's high, for a round end. */
private class Filled(private val share: Float) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val radius = with(density) { 23.dp.toPx() }
        val width = if (share <= 0f) 0f else maxOf(2 * radius, size.width * share)
        return Outline.Rounded(RoundRect(0f, 0f, width, size.height, CornerRadius(radius)))
    }
}

/** Asks before a poll is closed. */
@Composable
internal fun ClosePollDialog(onClose: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Close this poll?") },
        text = { Text("Nobody can vote after that, and it can't be opened again.") },
        confirmButton = { TextButton(onClick = { onDismiss(); onClose() }) { Text("Close poll") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** Whoever made a poll can close it, once. */
internal val MessageView.canClosePoll: Boolean get() = outgoing && !deleted && poll?.closed == false

/** A sheet from the bottom with a title and something to close it with. */
@Composable
private fun PollSheet(title: String, close: String, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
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
                    Text(title, style = displayStyle(22.sp), color = t.text, modifier = Modifier.weight(1f))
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

/** Who chose what in a poll. */
@Composable
private fun PollVotes(poll: PollView, me: String, onDismiss: () -> Unit) {
    val t = tones()
    val profiles = LocalProfiles.current
    val pressed = remember { PressedLink() }
    PollSheet("Votes", close = "Done", onDismiss) {
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Question(poll, t.text, pressed, Modifier.padding(horizontal = 4.dp))
            poll.options.forEach { option ->
                KitLabel(option.text, trailing = "${option.voters.size}")
                KitCard {
                    if (option.voters.isEmpty()) {
                        Text("Nobody", color = t.secondary, fontSize = 16.sp, modifier = Modifier.fillMaxWidth().padding(14.dp))
                    }
                    option.voters.forEach { voter ->
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 9.dp).semantics(mergeDescendants = true) {},
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Avatar(voter, size = 32)
                            Text(if (voter == me) "You" else profiles.nameOf(voter), color = t.text, fontSize = 16.sp)
                        }
                    }
                }
            }
        }
    }
}

/** A poll as it was made. */
class NewPoll(val question: String, val answers: List<String>, val multiple: Boolean)

/** Asks a chat to choose: a question, and 2 to 10 answers. */
@Composable
internal fun NewPollSheet(onSend: (NewPoll) -> Unit, onDismiss: () -> Unit) {
    val limits = remember { pollLimits() }
    var question by rememberSaveable { mutableStateOf("") }
    var answers by rememberSaveable { mutableStateOf(listOf("", "")) }
    var multiple by rememberSaveable { mutableStateOf(false) }
    val filled = answers.map { it.trim() }.filter { it.isNotEmpty() }
    // Two answers say the same, which nobody could choose between.
    val doubles = filled.distinctBy { it.lowercase() }.size < filled.size
    val ready = question.isNotBlank() && filled.size >= limits.minOptions.toInt() && !doubles
    val focus = remember { FocusRequester() }

    PollSheet("New poll", close = "Cancel", onDismiss) {
        // In the sheet, which has the field to focus.
        LaunchedEffect(Unit) { focus.requestFocus() }
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            KitLabel("Question")
            KitCard {
                PollField("What do you want to ask?", question, Modifier.focusRequester(focus)) { question = it.cut(limits.maxQuestion) }
            }
            KitLabel("Answers")
            KitCard {
                answers.forEachIndexed { i, answer ->
                    PollField("Answer ${i + 1}", answer, last = i + 1 == limits.maxOptions.toInt()) { typed ->
                        val changed = answers.mapIndexed { at, old -> if (at == i) typed.cut(limits.maxOption) else old }
                        // An empty one stays at the end, to type the next in.
                        answers = if (changed.last().isNotEmpty() && changed.size < limits.maxOptions.toInt()) changed + "" else changed
                    }
                }
            }
            Spacer(Modifier.height(2.dp))
            KitCard {
                SwitchRow("More than one answer", multiple, supporting = "Everyone can choose several.") { multiple = it }
            }
            KitFoot(if (doubles) "Two answers are the same." else "Everyone in the chat sees who chose what.")
        }
        BigButton("Send poll", enabled = ready, modifier = Modifier.padding(horizontal = 16.dp)) {
            onSend(NewPoll(question, filled, multiple))
            onDismiss()
        }
    }
}

@Composable
private fun PollField(hint: String, value: String, modifier: Modifier = Modifier, last: Boolean = false, onChange: (String) -> Unit) {
    val t = tones()
    Box(Modifier.fillMaxWidth().heightIn(min = 50.dp).padding(horizontal = 14.dp, vertical = 14.dp), contentAlignment = Alignment.CenterStart) {
        if (value.isEmpty()) Text(hint, color = t.secondary, fontSize = 16.sp, modifier = Modifier.clearAndSetSemantics {})
        BasicTextField(
            value, onChange, singleLine = true,
            textStyle = TextStyle(color = t.text, fontSize = 16.sp),
            cursorBrush = SolidColor(t.text),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = if (last) ImeAction.Done else ImeAction.Next),
            modifier = modifier.fillMaxWidth().semantics { contentDescription = hint },
        )
    }
}

/** At most this many characters of it. */
private fun String.cut(most: UInt): String =
    if (codePointCount(0, length) <= most.toInt()) this else substring(0, offsetByCodePoints(0, most.toInt()))
