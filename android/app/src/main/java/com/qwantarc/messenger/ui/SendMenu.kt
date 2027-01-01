package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.media.AttachmentTray
import kotlin.math.roundToInt

// The button that sends, and the other ways to send in a menu over it once
// it's held. It isn't Android's menu: the finger that holds the button goes
// on to a choice in one go, and what's under the menu stays as it is, the
// keyboard too. The iPhone app has the same (SendMenu.swift).

/** The other ways to send a message. */
internal class SendMenu(
    val silently: () -> Unit,
    /** At this time. Null where nothing can wait: files, and in vanish mode. */
    val later: ((Long) -> Unit)?,
    /** In a thread: whether the reply shows in the chat too. Null elsewhere. */
    val alsoInChat: Boolean? = null,
    val onAlsoInChat: (Boolean) -> Unit = {},
)

/** What the held button offers. The page shows it, over everything ([SendChoicesMenu]). */
internal class SendChoices {
    class Choice(val title: String, val icon: ImageVector, val action: () -> Unit)

    var all by mutableStateOf(emptyList<Choice>())
        private set
    var isOpen by mutableStateOf(false)
        private set

    /** The choice under the finger that held the button and is still down. */
    var pointed by mutableStateOf<Int?>(null)
        private set

    /** The button, in the window. */
    var button by mutableStateOf(Rect.Zero)

    fun open(choices: List<Choice>) {
        if (choices.isEmpty()) return
        all = choices
        pointed = null
        isOpen = true
    }

    fun close() {
        isOpen = false
        pointed = null
    }

    fun choose(index: Int) {
        val choice = all.getOrNull(index)
        if (!isOpen || choice == null) return
        close()
        choice.action()
    }

    fun size(density: Density): Size = with(density) { Size((WIDTH * grown).toPx(), (ROW * grown * all.size + EDGE * 2).toPx()) }

    /** The menu, in the window: over the button, ending where that ends. */
    fun place(density: Density): Rect {
        val size = size(density)
        return Rect(Offset(button.right - size.width, button.top - with(density) { 14.dp.toPx() } - size.height), size)
    }

    /** That finger goes on to one of them, and is let go there. */
    fun point(at: Offset, density: Density) {
        if (!isOpen) return
        val place = place(density)
        val under = with(density) { ((at.y - place.top - EDGE.toPx()) / (ROW * grown).toPx()).toInt() }
        pointed = under.takeIf { place.contains(at) && it in all.indices }
    }

    fun letGo() {
        pointed?.let(::choose)
    }

}

private val WIDTH = 262.dp
private val ROW = 43.dp
private val EDGE = 8.dp

/** With large text the menu is larger, as far as a phone has room for it. */
private val Density.grown: Float get() = fontScale.coerceIn(1f, 1.2f)

/** Goes over a page with a composer: the menu of its send button. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun BoxScope.SendChoicesMenu(choices: SendChoices) {
    val density = LocalDensity.current
    val view = LocalView.current
    // The page, in the window.
    var page by remember { mutableStateOf(Offset.Zero) }
    // Before whatever else there is to go back from.
    if (choices.isOpen) BackHandler { choices.close() }
    // The keyboard gets to go back first, and takes the menu along.
    val keyboard = WindowInsets.imeAnimationTarget.getBottom(density) > 0
    LaunchedEffect(keyboard) { if (!keyboard) choices.close() }
    LaunchedEffect(choices.pointed) { if (choices.pointed != null) view.tick() }
    Box(Modifier.matchParentSize().onGloballyPositioned { page = it.positionInWindow() }) {
        if (choices.isOpen) {
            // A touch anywhere else only puts it away.
            Box(
                Modifier.fillMaxSize().pointerInput(choices) {
                    awaitEachGesture {
                        awaitFirstDown().consume()
                        choices.close()
                    }
                },
            )
        }
        // Room for its shadow, which it comes and goes with.
        val around = 40.dp
        val (wide, tall) = choices.size(density)
        val edge = with(density) { around.toPx() }
        AnimatedVisibility(
            choices.isOpen,
            Modifier.layout { menu, limits ->
                val place = choices.place(this).inflate(around.toPx())
                val laid = menu.measure(Constraints.fixed(place.width.roundToInt(), place.height.roundToInt()))
                layout(limits.maxWidth, limits.maxHeight) { laid.place((place.left - page.x).roundToInt(), (place.top - page.y).roundToInt()) }
            },
            // It grows out of the button.
            enter = fadeIn(tween(120)) + scaleIn(
                spring(dampingRatio = 0.76f, stiffness = 580f), initialScale = 0.4f,
                transformOrigin = TransformOrigin((wide + edge) / (wide + 2 * edge), (tall + edge) / (tall + 2 * edge)),
            ),
            exit = fadeOut(tween(140)),
        ) {
            CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.2f))) {
                Ways(choices, Modifier.padding(around))
            }
        }
    }
}

@Composable
private fun Ways(choices: SendChoices, modifier: Modifier) {
    val dark = isDark()
    val shape = RoundedCornerShape(24.dp)
    val color = if (dark) Color(0xFFF3F2EE) else Palette.Ink
    val row = ROW * LocalDensity.current.grown
    Column(
        // Not see-through: the words under it would be in the way.
        modifier.fillMaxSize().shadow(24.dp, shape).clip(shape).background(if (dark) Color(0xFF38383D) else Color.White)
            .border(0.7.dp, if (dark) Color.White.copy(alpha = 0.18f) else Color.Black.copy(alpha = 0.08f), shape)
            .padding(vertical = EDGE).semantics { paneTitle = "Ways to send" },
    ) {
        choices.all.forEachIndexed { index, choice ->
            val source = remember { MutableInteractionSource() }
            val pressed by source.collectIsPressedAsState()
            val lit = if (dark) Color.White.copy(alpha = 0.12f) else Color.Black.copy(alpha = 0.07f)
            Row(
                Modifier.fillMaxWidth().height(row).background(if (pressed || choices.pointed == index) lit else Color.Transparent)
                    .clickable(source, indication = null, role = Role.Button) { choices.choose(index) }.padding(horizontal = 18.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(13.dp),
            ) {
                Icon(choice.icon, contentDescription = null, tint = color, modifier = Modifier.size(22.dp))
                Text(choice.title, fontSize = 16.5.sp, color = color, maxLines = 1)
            }
        }
    }
}

/**
 * The round button that sends. Held, it offers the other ways. With a time
 * picked for the message it's a clock.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun SendButton(
    tray: AttachmentTray?,
    canSend: Boolean,
    more: SendMenu?,
    onSend: () -> Unit,
    /** At once, after a time was picked for it. */
    onSendNow: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    val source = remember { MutableInteractionSource() }
    val time = tray?.time
    val label = if (time == null) "Send" else if (tray.showsTime) TimeFor.Sending.words(time) else "Choose when to send"
    val ways = if (tray == null || more == null || !canSend) emptyList() else buildList {
        more.alsoInChat?.let { on ->
            add(
                if (on) SendChoices.Choice("Only in the thread", Glyphs.InThread) { more.onAlsoInChat(false) }
                else SendChoices.Choice("Also send to the chat", Glyphs.Bubble) { more.onAlsoInChat(true) },
            )
        }
        if (time != null) add(SendChoices.Choice("Send now", Glyphs.Up, onSendNow))
        add(SendChoices.Choice("Send without a sound", Glyphs.Silent) {
            tray.sendsNow()
            tray.close()
            more.silently()
        })
        if (more.later != null && time == null) add(SendChoices.Choice("Send later…", Glyphs.Later) { tray.pickTime() })
    }
    Box(
        Modifier
            .then(if (tray == null) Modifier else Modifier.onGloballyPositioned { tray.choices.button = it.boundsInWindow() }.goesOnTo(tray.choices))
            .pressScale(source)
            .size(46.dp)
            .clip(CircleShape)
            .background(Palette.Marigold.copy(alpha = if (canSend) 1f else 0.45f))
            .combinedClickable(
                enabled = canSend,
                interactionSource = source,
                indication = null,
                role = Role.Button,
                onLongClickLabel = if (ways.isEmpty()) null else "More ways to send",
                onLongClick = if (ways.isEmpty()) null else ({
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    tray?.choices?.open(ways)
                }),
                onClick = onSend,
            )
            .semantics {
                contentDescription = label
                customActions = ways.map { way -> CustomAccessibilityAction(way.title) { way.action(); true } }
            },
        contentAlignment = Alignment.Center,
    ) {
        AnimatedContent(
            time != null,
            transitionSpec = { (fadeIn(tween(160)) + scaleIn(tween(200), initialScale = 0.5f)).togetherWith(fadeOut(tween(100)) + scaleOut(tween(160), targetScale = 0.5f)) },
            contentAlignment = Alignment.Center,
            label = "send",
        ) { later ->
            Icon(if (later) Glyphs.ClockBold else Glyphs.ArrowUp, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(if (later) 25.dp else 21.dp))
        }
    }
}

/** After a hold the finger is still down, and can go on to one of the [choices]. */
private fun Modifier.goesOnTo(choices: SendChoices): Modifier = pointerInput(choices) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        do {
            val finger = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
            if (finger.pressed) choices.point(choices.button.topLeft + finger.position, this) else choices.letGo()
        } while (finger.pressed)
    }
}
