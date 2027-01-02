package com.qwantarc.messenger.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.lazy.LazyListLayoutInfo
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Opening a chat or a thread at one of its messages: one that was found, or
// that we're reminded of.

/** Which message lights up, just come to. */
internal class Found {
    var id by mutableStateOf<String?>(null)
}

/**
 * Brings the message that's looked for into view, once it's there, and lights
 * it up. [placeOf] says where in the list it is, below 0 if it isn't.
 */
@Composable
internal fun rememberFound(state: UiState, model: AppViewModel, list: LazyListState, placeOf: (String) -> Int): Found {
    val found = remember { Found() }
    val place = state.focus?.let { placeOf(it.messageId) } ?: -1
    // A little of what came before it shows as well.
    val above = with(LocalDensity.current) { 90.dp.roundToPx() }
    LaunchedEffect(state.focus, place >= 0) {
        val focus = state.focus ?: return@LaunchedEffect
        if (place < 0) return@LaunchedEffect
        list.scrollToItem(place, -above)
        found.id = focus.messageId
        model.focused(focus)
    }
    return found
}

/** Gets more of the chat as one nears the end of what's there of it. */
@Composable
internal fun LooksFurther(state: UiState, model: AppViewModel, list: LazyListState) {
    val around by rememberUpdatedState(state.around)
    LaunchedEffect(list) {
        snapshotFlow {
            val seen = list.layoutInfo.visibleItemsInfo
            val now = around
            when {
                now == null || seen.isEmpty() -> null
                now.moreBefore && seen.first().index < 10 -> now to true
                now.moreAfter && seen.last().index >= list.layoutInfo.totalItemsCount - 10 -> now to false
                else -> null
            }
        }.collect { if (it != null) model.lookFurther(before = it.second) }
    }
}

/**
 * The way back down, in the corner of a chat or a thread. It comes once there's
 * more than a screen of messages under what's in sight, or [always].
 */
@Composable
internal fun BoxScope.BackDown(list: LazyListState, always: Boolean = false, onClick: () -> Unit) {
    var far by remember(list) { mutableStateOf(false) }
    LaunchedEffect(list) { snapshotFlow { list.layoutInfo }.collect { far = it.isFar(far) } }
    AnimatedVisibility(
        far || always,
        Modifier.align(Alignment.BottomEnd).padding(end = 14.dp, bottom = 12.dp),
        enter = fadeIn(tween(160)) + scaleIn(tween(200, easing = EaseOut), initialScale = 0.7f),
        exit = fadeOut(tween(140)) + scaleOut(tween(160, easing = EaseOut), targetScale = 0.7f),
    ) { RoundButton(Glyphs.Down, "Back to the latest messages", onClick = onClick) }
}

/** All the way down: [last] may be taller than the screen. */
internal suspend fun LazyListState.goToEnd(last: Int) {
    if (last < 0) return
    animateScrollToItem(last)
    val tall = layoutInfo.visibleItemsInfo.lastOrNull()?.size ?: return
    if (canScrollForward) animateScrollBy(tall.toFloat())
}

/** About, as messages that were never in sight have no height yet. It stays far until it's only half a screen. */
private fun LazyListLayoutInfo.isFar(before: Boolean): Boolean {
    val last = visibleItemsInfo.lastOrNull() ?: return before
    val cut = last.offset + last.size - (viewportEndOffset - afterContentPadding)
    val each = visibleItemsInfo.sumOf { it.size } / visibleItemsInfo.size
    val under = cut + (totalItemsCount - 1 - last.index) * each
    return under > if (before) viewportSize.height / 2 else viewportSize.height
}

/** What the ring around a message goes by: the bubble, a picture on its own, or the cards of an album. */
internal class MessageOutline(
    val corners: RoundedCornerShape,
    /** Where that is in the message's own bounds. */
    val place: DrawScope.() -> Rect = { size.toRect() },
)

/**
 * A message that was just come to: a ring closes in around it, and it gives a
 * nudge. The ring goes by itself. An album and what was written with it have
 * a ring each.
 */
@Composable
internal fun Modifier.litUp(on: Boolean, outlines: () -> List<MessageOutline>, onOut: () -> Unit): Modifier {
    if (!on) return this
    val still = reduceMotion()
    val near = remember { Animatable(if (still) 1f else 0f) }
    val light = remember { Animatable(1f) }
    val nudge = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        if (still) {
            delay(2_000)
        } else {
            // A chat that's only just opening is drawn first.
            delay(120)
            launch { near.animateTo(1f, tween(260, easing = EaseOut)) }
            launch {
                nudge.animateTo(1f, tween(190, easing = EaseOut))
                nudge.animateTo(0f, tween(260, easing = EaseOut))
            }
            delay(1_340)
            light.animateTo(0f, tween(950, easing = EaseOut))
        }
        onOut()
    }
    val color = tones().arrived
    return graphicsLayer {
        // A tall one grows by no more than a wide one.
        val scale = 1f + nudge.value * minOf(0.045f, 14.dp.toPx() / maxOf(size.width, size.height, 1f))
        scaleX = scale
        scaleY = scale
    }.drawWithContent {
        drawContent()
        val line = 2.5.dp.toPx()
        // Its outer edge is this far out.
        val out = (5f + 8f * (1f - near.value)).dp.toPx()
        for (outline in outlines()) drawRing(outline, out - line / 2, line, color.copy(alpha = near.value * light.value))
    }
}

private fun ContentDrawScope.drawRing(outline: MessageOutline, more: Float, line: Float, color: Color) {
    val around = outline.place(this)
    fun CornerSize.grown() = CornerSize(toPx(around.size, this@drawRing) + more)
    val ring = with(outline.corners) { RoundedCornerShape(topStart.grown(), topEnd.grown(), bottomEnd.grown(), bottomStart.grown()) }
        .createOutline(Size(around.width + 2 * more, around.height + 2 * more), layoutDirection, this)
    translate(around.left - more, around.top - more) { drawOutline(ring, color, style = Stroke(line)) }
}
