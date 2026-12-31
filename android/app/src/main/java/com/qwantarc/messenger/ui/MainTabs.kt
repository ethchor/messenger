package com.qwantarc.messenger.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.UiState
import kotlin.math.absoluteValue

/** The tabs at the bottom, as on iPhone: chats, the map, and you, and expenses for who wants them there. */
enum class MainTab { Chats, Expenses, Map, You }

private val AllTabs = MainTab.entries.toList()
private val WithoutExpenses = AllTabs - MainTab.Expenses

fun UiState.currentTab(): MainTab = when {
    mapOpen -> MainTab.Map
    // Not a tab: it's over the one it was opened from.
    expensesOpen && expensesTab -> MainTab.Expenses
    settingsOpen -> MainTab.You
    else -> MainTab.Chats
}

/** A finger on the bar. Until it moves, it's a tap. */
private data class BarTouch(val x: Dp, val over: MainTab, val drags: Boolean)

private val TabGap = 2.dp

/**
 * A black pill of tabs over the screen's foot: the chosen one is a marigold
 * capsule with its name, the others just icons. Chats carries the unread
 * count. The capsule can be dragged: it follows the finger, and the tab it's
 * let go on opens. The iPhone app has the same bar (FloatingTabBar).
 */
@Composable
fun MainTabBar(state: UiState, model: AppViewModel, modifier: Modifier = Modifier) {
    val current = state.currentTab()
    val tabs = if (state.expensesTab) AllTabs else WithoutExpenses
    // What each chat adds: nothing for a muted or archived one.
    val unread = state.conversations.sumOf { it.badge.toInt() }
    val t = tones()
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    var touch by remember { mutableStateOf<BarTouch?>(null) }
    // The tab that was picked, until the app has opened it.
    var going by remember { mutableStateOf<MainTab?>(null) }
    LaunchedEffect(current) { going = null }
    val resting by rememberUpdatedState(going ?: current)
    val drags = touch?.drags == true
    val shown = touch?.takeIf { it.drags }?.over ?: resting

    // How wide each name is. The places are worked out from it, so the
    // capsule and the tabs move as one.
    val label = LocalTextStyle.current.merge(TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold))
    val measurer = rememberTextMeasurer()
    val names = remember(density, label) {
        MainTab.entries.associateWith { with(density) { measurer.measure(it.name, label, maxLines = 1).size.width.toDp() } }
    }
    fun width(item: MainTab, chosen: MainTab) = if (item == chosen) 62.dp + names.getValue(item) else 50.dp
    fun start(item: MainTab, chosen: MainTab) =
        tabs.takeWhile { it != item }.fold(0.dp) { sum, each -> sum + width(each, chosen) + TabGap }
    fun itemAt(x: Dp, chosen: MainTab) = tabs.lastOrNull { x >= start(it, chosen) } ?: MainTab.Chats

    // A lambda, not a function: two references to a local function count as
    // equal, so the gesture would keep the first one, and the tab it knew.
    val open: (MainTab) -> Unit = { tab ->
        if (tab == current && state.expensesOpen && !state.expensesTab) model.closeExpenses()
        if (tab != current) {
            going = tab
            when (tab) {
                MainTab.Chats -> { model.closeMap(); model.closeExpenses(); model.closeSettings() }
                MainTab.Expenses -> { model.closeMap(); model.closeSettings(); model.openExpenses() }
                MainTab.Map -> { model.closeSettings(); model.closeExpenses(); model.openMap() }
                MainTab.You -> { model.closeMap(); model.closeExpenses(); model.openSettings() }
            }
        }
    }
    val opens by rememberUpdatedState(open)

    // It keeps up with the finger, and settles with a little bounce.
    fun <T> move() = if (drags) spring<T>(dampingRatio = 0.78f, stiffness = 580f) else spring<T>(dampingRatio = 0.7f, stiffness = 224f)
    val wide = width(shown, shown)
    // Under its tab, or under the finger, giving a little past the ends.
    val wanted = touch?.takeIf { it.drags }?.let { it.x - wide / 2 } ?: start(resting, resting)
    val kept = wanted.coerceIn(0.dp, start(MainTab.You, shown) + width(MainTab.You, shown) - wide)
    val left by animateDpAsState(kept + (wanted - kept) * 0.08f, move(), label = "capsule")
    val length by animateDpAsState(wide, move(), label = "length")
    val lift by animateFloatAsState(if (drags) 1f else 0f, move(), label = "lift")

    Box(
        modifier
            .navigationBarsPadding()
            .padding(bottom = 8.dp)
            .shadow(16.dp, RoundedCornerShape(50), ambientColor = Color.Black.copy(alpha = 0.28f), spotColor = Color.Black.copy(alpha = 0.28f))
            .background(t.pill, RoundedCornerShape(50))
            .border(1.dp, t.pillLine, RoundedCornerShape(50))
            .padding(6.dp)
            .pointerInput(names, tabs) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    var on = BarTouch(down.position.x.toDp(), itemAt(down.position.x.toDp(), resting), drags = false)
                    try {
                        touch = on
                        while (true) {
                            val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            val x = change.position.x.toDp()
                            val moves = on.drags || (change.position.x - down.position.x).absoluteValue > viewConfiguration.touchSlop / 2
                            val over = itemAt(x, if (on.drags) on.over else resting)
                            if (!change.pressed) {
                                // Taken away by the system: nothing opens.
                                if (!change.isConsumed) opens(over)
                                change.consume()
                                break
                            }
                            if (moves && over != (if (on.drags) on.over else resting)) haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                            on = BarTouch(x, over, moves)
                            touch = on
                            change.consume()
                        }
                    } finally {
                        touch = null
                    }
                }
            },
    ) {
        Box(
            Modifier
                .offset { IntOffset(left.roundToPx(), 0) }
                .size(length, 50.dp)
                .graphicsLayer {
                    scaleX = 1f + 0.14f * lift
                    scaleY = scaleX
                    shadowElevation = 6.dp.toPx() * lift.coerceIn(0f, 1f)
                    shape = CircleShape
                }
                .background(Palette.Marigold, CircleShape)
                .border(1.dp, Color.White.copy(alpha = 0.6f * lift.coerceIn(0f, 1f)), CircleShape),
        )
        Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(TabGap)) {
            tabs.forEach { item ->
                val long by animateDpAsState(width(item, shown), move(), label = "tab")
                val scale by animateFloatAsState(
                    when {
                        drags -> if (item == shown) 1.08f else 1f
                        touch?.over == item -> 0.94f
                        else -> 1f
                    },
                    move(), label = "press",
                )
                TabItem(item, chosen = item == shown, badge = if (item == MainTab.Chats) unread else 0,
                    me = state.account?.username,
                    Modifier.width(long).graphicsLayer { scaleX = scale; scaleY = scale }
                        .clearAndSetSemantics {
                            contentDescription = if (item == MainTab.Chats && unread > 0) "Chats, $unread unread" else item.name
                            role = Role.Tab
                            selected = item == resting
                            onClick { open(item); true }
                        },
                )
            }
        }
    }
}

@Composable
private fun TabItem(item: MainTab, chosen: Boolean, badge: Int, me: String?, modifier: Modifier) {
    val t = tones()
    val tint by animateColorAsState(if (chosen) Palette.Ink else t.idleTab, tween(160), label = "tint")
    val name by animateFloatAsState(if (chosen) 1f else 0f, tween(160), label = "name")
    Row(
        modifier.height(50.dp).padding(start = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box {
            val icon = when (item) {
                MainTab.Chats -> Glyphs.ChatsFilled
                MainTab.Expenses -> Glyphs.RupeeFilled
                MainTab.Map -> Glyphs.MapFilled
                MainTab.You -> Glyphs.Profile
            }
            // You are your own picture.
            if (item == MainTab.You && me != null) Avatar(me, size = 26)
            else Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(22.dp))
            if (badge > 0) {
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        // Clear of the name, when that's beside it.
                        .offset(x = if (chosen) 5.dp else 12.dp, y = (-8).dp)
                        .defaultMinSize(minWidth = 18.dp, minHeight = 18.dp)
                        .background(Palette.Marigold, CircleShape)
                        .border(2.dp, t.pill, CircleShape)
                        .padding(horizontal = 5.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        if (badge > 99) "99+" else badge.toString(),
                        color = Palette.Ink,
                        fontSize = 11.sp,
                        lineHeight = 11.sp,
                        fontWeight = FontWeight.Bold,
                    )
                }
            }
        }
        Text(
            item.name, color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false,
            modifier = Modifier.wrapContentWidth(Alignment.Start, unbounded = true).alpha(name),
        )
    }
}

/** A toolbar button in a round pill, like the iPhone's glass buttons. */
@Composable
fun RoundBarButton(onClick: () -> Unit, contentDescription: String, icon: androidx.compose.ui.graphics.vector.ImageVector) {
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surface,
        shadowElevation = 3.dp,
        modifier = Modifier.padding(horizontal = 8.dp).size(40.dp),
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(icon, contentDescription = contentDescription, tint = MaterialTheme.colorScheme.onSurface, modifier = Modifier.size(20.dp))
        }
    }
}
