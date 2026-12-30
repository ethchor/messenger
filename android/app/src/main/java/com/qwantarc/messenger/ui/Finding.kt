package com.qwantarc.messenger.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import kotlinx.coroutines.delay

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

/** The light on a message that was just come to, which goes out by itself. */
@Composable
internal fun Modifier.litUp(on: Boolean, onOut: () -> Unit): Modifier {
    if (!on) return this
    val still = reduceMotion()
    val light = remember { Animatable(1f) }
    LaunchedEffect(Unit) {
        delay(1_000)
        if (still) delay(1_000) else light.animateTo(0f, tween(900))
        onOut()
    }
    return drawBehind { drawRoundRect(Palette.Marigold.copy(alpha = 0.3f * light.value), cornerRadius = CornerRadius(18.dp.toPx())) }
}
