package com.qwantarc.messenger.ui

import android.os.Build
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.TopAppBarColors
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

// What scrolls goes up under a page's header blurred, more and more towards
// the top, as in WhatsApp. On the iPhone that's Apple's own soft edge
// (HeaderBlur.swift); this is drawn to its numbers, so both phones look the
// same. Android can blur from version 12 on. Before that only the page's
// colour thickens, and more of it.

/**
 * A page that goes up under its [header]. The header keeps [gap] free under
 * it, where the blur thins out, so the page itself starts without one: its
 * scrolling part takes the room it's given as its padding, and the scrolling
 * that comes with it. (A list has its own: it says how far it has [moved].)
 * The page draws its own ground, as what's blurred has to be solid.
 */
@Composable
fun HeaderPage(
    header: @Composable () -> Unit,
    modifier: Modifier = Modifier,
    colour: Color = tones().home,
    gap: Dp = 16.dp,
    moved: (() -> Int)? = null,
    content: @Composable BoxScope.(HeaderRoom) -> Unit,
) {
    val page = rememberPage()
    val scroll = rememberScrollState()
    val room = remember(scroll) { HeaderRoom(scroll) }
    Layout(
        content = {
            Box(Modifier.keptAs(page)) { content(room) }
            Box(Modifier.headerBlur(page, colour, moved = moved ?: { scroll.value }).padding(bottom = gap)) { header() }
        },
        modifier = modifier.fillMaxSize(),
    ) { (content, header), constraints ->
        // The header first: the page starts under it.
        val top = header.measure(constraints.copy(minHeight = 0))
        room.top = top.height.toDp()
        val under = content.measure(constraints)
        layout(constraints.maxWidth, constraints.maxHeight) {
            under.place(0, 0)
            top.place(0, 0)
        }
    }
}

/** The same with Material's bar for a header, on Material's ground and clear of the navigation bar. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BarPage(bar: @Composable (TopAppBarColors) -> Unit, content: @Composable BoxScope.(HeaderRoom) -> Unit) {
    val ground = MaterialTheme.colorScheme.background
    Scaffold { room ->
        HeaderPage(
            header = { bar(TopAppBarDefaults.centerAlignedTopAppBarColors(containerColor = Color.Transparent)) },
            colour = ground,
        ) { top ->
            Box(Modifier.fillMaxSize().background(ground).padding(bottom = room.calculateBottomPadding())) { content(top) }
        }
    }
}

/** How much of the page its header covers, and the scrolling that takes the page under it. */
class HeaderRoom(val scroll: ScrollState) : PaddingValues {
    /** Set as the header is measured, just before the page is. */
    var top by mutableStateOf(0.dp)
        internal set

    override fun calculateTopPadding() = top
    override fun calculateBottomPadding() = 0.dp
    override fun calculateLeftPadding(layoutDirection: LayoutDirection) = 0.dp
    override fun calculateRightPadding(layoutDirection: LayoutDirection) = 0.dp
}

/** The same, with [bottom] free under the last thing. */
fun PaddingValues.withBottom(bottom: Dp): PaddingValues {
    val top = this
    return object : PaddingValues by top {
        override fun calculateBottomPadding() = bottom
    }
}

/** How far a list has gone up from its top. */
val LazyListState.moved: Int
    get() = if (firstVisibleItemIndex > 0) Int.MAX_VALUE else firstVisibleItemScrollOffset

/** The same for a list that starts at the bottom, as a chat does: how much of it is over its far end. */
val LazyListState.movedPastEnd: Int
    get() {
        val last = layoutInfo.visibleItemsInfo.lastOrNull() ?: return 0
        if (last.index < layoutInfo.totalItemsCount - 1) return Int.MAX_VALUE
        return (last.offset + last.size - (layoutInfo.viewportEndOffset - layoutInfo.afterContentPadding)).coerceAtLeast(0)
    }

/** Where a page is kept as it's drawn, for [headerBlur]. Null where Android can't blur. */
@Composable
fun rememberPage(): GraphicsLayer? {
    val layer = rememberGraphicsLayer()
    return layer.takeIf { Build.VERSION.SDK_INT >= Build.VERSION_CODES.S }
}

/** Draws the page as it is and keeps it in [page]. Its top left corner has to be the header's. */
fun Modifier.keptAs(page: GraphicsLayer?): Modifier = if (page == null) this else drawWithContent {
    page.record { this@drawWithContent.drawContent() }
    drawLayer(page)
}

/** One strength of blur: none [from] above the header's end, all of it [full] above. */
private class Blur(val sigma: Dp, val from: Dp, val full: Dp)

/** Each lies over the one before, so together they thicken towards the top. */
private val blurs = listOf(
    Blur(1.5.dp, from = (-14).dp, full = 6.dp),
    Blur(4.dp, from = 4.dp, full = 28.dp),
    Blur(10.dp, from = 26.dp, full = 60.dp),
)

/** How much of the page's colour lies over it, by how far above the header's end: as measured on the iPhone. */
private val tint = listOf(
    80 to 0.62f, 60 to 0.58f, 47 to 0.52f, 40 to 0.49f, 33 to 0.44f, 27 to 0.39f, 20 to 0.33f, 13 to 0.27f,
    7 to 0.2f, 0 to 0.14f, -7 to 0.09f, -13 to 0.045f, -20 to 0.015f, -26 to 0f,
)

/** The same where there's no blur to make the words behind unreadable. */
private val tintAlone = listOf(80 to 0.97f, 47 to 0.95f, 33 to 0.9f, 20 to 0.72f, 7 to 0.4f, 0 to 0.24f, -13 to 0.07f, -26 to 0f)

/**
 * Behind a header: the [page] under it blurred and in the page's [colour],
 * both thickening towards the top. The header ends [below] under this. With
 * nothing [moved] under it there's neither, so the page is sharp as it opens.
 */
fun Modifier.headerBlur(page: GraphicsLayer?, colour: Color, below: Dp = 0.dp, moved: () -> Int): Modifier = drawWithCache {
    val end = size.height + below.toPx()
    val layers = if (page == null) emptyList() else blurs.map { blur ->
        val layer = obtainGraphicsLayer()
        // Android turns a radius into a sigma this way; we need it the other way round.
        val radius = ((blur.sigma.toPx() - 0.5f) / 0.57735f).coerceAtLeast(0.1f)
        layer.renderEffect = BlurEffect(radius, radius, TileMode.Clamp)
        layer.clip = true
        val height = (end - blur.from.toPx()).coerceAtLeast(1f)
        val solid = ((end - blur.full.toPx()) / height).coerceIn(0f, 1f)
        val mask = Brush.verticalGradient(0f to Color.Black, solid to Color.Black, 1f to Color.Transparent, endY = height)
        Triple(layer, IntSize(size.width.toInt().coerceAtLeast(1), height.toInt().coerceAtLeast(1)), mask)
    }
    val stops = if (page == null) tintAlone else tint
    val foot = end - stops.last().first.dp.toPx()
    val over = Brush.verticalGradient(
        *stops.map { (above, much) -> ((end - above.dp.toPx()) / foot).coerceIn(0f, 1f) to colour.copy(alpha = much) }.toTypedArray(),
        endY = foot,
    )
    val all = 16.dp.toPx()
    onDrawBehind {
        val much = (moved() / all).coerceIn(0f, 1f)
        if (much == 0f) return@onDrawBehind
        layers.forEach { (layer, area, mask) ->
            layer.record(size = area) {
                drawLayer(page!!)
                drawRect(mask, blendMode = BlendMode.DstIn)
            }
            layer.alpha = much
            drawLayer(layer)
        }
        drawRect(over, size = Size(size.width, foot), alpha = much)
    }
}
