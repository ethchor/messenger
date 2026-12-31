package com.qwantarc.messenger.ui

import android.content.Intent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * You, at the top of the You tab and of Profile: a black card with the app's Q
 * engraved in it ([BigQ]). On it are your name, what you're up to, which a tap
 * changes, and buttons to edit your profile, on Profile itself there's none, and
 * to share your name. A tap on the Q lets your ink run into it, or out again.
 * The iPhone app has the same card (MeCard).
 */
@Composable
internal fun MeCard(username: String, online: Boolean, onEdit: (() -> Unit)?, onStatus: () -> Unit) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val appearance = LocalAppearance.current
    val still = reduceMotion()
    val inked = appearance.inkedCard
    // The Q is engraved as You opens, and the ink follows. On Profile it's the
    // card you just saw: it's all there already.
    val whole = still || onEdit == null
    val cut = remember { Animatable(if (whole) 1f else 0f) }
    val ink = remember { Animatable(if (whole && inked) 1f else 0f) }
    LaunchedEffect(Unit) {
        if (whole) return@LaunchedEffect
        // Once the page is there to be seen.
        delay(200)
        launch { cut.animateTo(1f, tween(1000, easing = FastOutSlowInEasing)) }
        if (appearance.inkedCard) ink.animateTo(1f, tween(1000, delayMillis = 400, easing = FastOutSlowInEasing))
    }
    LaunchedEffect(inked) {
        // The first time, it waits for the Q.
        if (cut.value < 1f) return@LaunchedEffect
        if (still) ink.snapTo(if (inked) 1f else 0f) else ink.animateTo(if (inked) 1f else 0f, tween(1000, easing = FastOutSlowInEasing))
    }

    val name = LocalProfiles.current.bareNameOf(username).takeIf { it != username }
    val now = everyMinute()
    val status = LocalProfiles.current.statusOf(username, now)?.words(now)
    val line = if (online) status ?: "What are you up to?" else listOfNotNull("Offline", status).joinToString(" · ")
    val shape = RoundedCornerShape(26.dp)
    Box(
        Modifier.fillMaxWidth().height(140.dp).clip(shape)
            // On a black page too, it has an edge.
            .border(1.dp, Color.White.copy(alpha = if (isDark()) 0.13f else 0.06f), shape),
    ) {
        BigQ(
            appearance.ink.flow, { cut.value }, { ink.value }, still,
            Modifier.fillMaxSize().clickable(interactionSource = null, indication = null) {
                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                appearance.changeInkedCard(!inked)
            }.clearAndSetSemantics {},
        )
        Words(name, username, line, Palette.Cream, 0.76f, Modifier.onInk({ ink.value }, on = false))
        // Dark where they're on the ink.
        Words(name, username, line, Palette.Ink, 0.86f, Modifier.onInk({ ink.value }, on = true))
        // Where a tap is for the words. The rest of the card is the Q's.
        Box(
            Modifier.align(Alignment.BottomStart).size(210.dp, 92.dp)
                .clickable(interactionSource = null, indication = null, onClickLabel = "Change your status", role = Role.Button, onClick = onStatus)
                .semantics { contentDescription = listOfNotNull(name, "@$username", line).joinToString(", ") },
        )
        Row(Modifier.align(Alignment.TopEnd).padding(12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (onEdit != null) CardButton(Glyphs.Pencil, "Edit profile", onEdit)
            CardButton(Glyphs.Share, "Share @$username") {
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "Find me on Qchat: @$username")
                context.startActivity(Intent.createChooser(send, null))
            }
        }
    }
}

@Composable
private fun Words(name: String?, username: String, line: String, color: Color, soft: Float, modifier: Modifier) {
    Column(
        modifier.fillMaxSize().clearAndSetSemantics {}.padding(start = 18.dp, end = 96.dp, bottom = 15.dp),
        verticalArrangement = Arrangement.spacedBy(1.dp, Alignment.Bottom),
    ) {
        if (name != null) Text(name, color = color, fontSize = 14.sp, lineHeight = 18.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        BoxWithConstraints {
            // A long name is smaller.
            val measurer = rememberTextMeasurer()
            val style = TextStyle(fontFamily = TextFont, fontWeight = FontWeight.Bold, letterSpacing = (-0.022).em)
            val size = remember(username, constraints.maxWidth) {
                (30 downTo 19).firstOrNull { measurer.measure("@$username", style.copy(fontSize = it.sp), maxLines = 1).size.width <= constraints.maxWidth } ?: 18
            }
            Text("@$username", color = color, fontSize = size.sp, lineHeight = 36.sp, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(line, color = color.copy(alpha = soft), fontSize = 14.sp, lineHeight = 18.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun CardButton(icon: ImageVector, label: String, onClick: () -> Unit) {
    val press = remember { MutableInteractionSource() }
    Box(
        Modifier.pressScale(press).size(35.dp).background(Palette.Cream, CircleShape)
            .clickable(press, indication = null, onClickLabel = label, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = label, tint = Palette.Ink, modifier = Modifier.size(17.dp)) }
}
