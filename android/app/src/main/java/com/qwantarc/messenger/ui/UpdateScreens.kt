package com.qwantarc.messenger.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.draw.drawBehind
import androidx.compose.animation.core.spring
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Opens Qchat's page in Google Play, or on the web where there's no Google Play. */
private fun openStore(context: Context) {
    val id = context.packageName
    for (page in listOf("market://details?id=$id", "https://play.google.com/store/apps/details?id=$id")) {
        if (runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(page))) }.isSuccess) return
    }
}

/**
 * When the server doesn't take this version any more: a black card, with the Q
 * of the card on You, over the chats, which can't be used until then. Nothing
 * on the phone is touched. The iPhone app has the same (UpdateViews.swift).
 */
@Composable
internal fun UpdateRequiredScreen() {
    val context = LocalContext.current
    val still = reduceMotion()
    val shown = remember { Animatable(if (still) 1f else 0f) }
    val cut = remember { Animatable(if (still) 1f else 0f) }
    LaunchedEffect(Unit) {
        launch { shown.animateTo(1f, spring(dampingRatio = 0.85f, stiffness = 180f)) }
        delay(350)
        cut.animateTo(1f, tween(1000, easing = FastOutSlowInEasing))
    }
    // Back leaves the app: the chats can't be used.
    BackHandler { (context as? android.app.Activity)?.moveTaskToBack(true) }
    val shape = RoundedCornerShape(34.dp)
    // Takes every touch, so none gets to the chats.
    Box(
        Modifier.fillMaxSize().drawBehind { drawRect(Color.Black, alpha = 0.5f * shown.value.coerceIn(0f, 1f)) }
            .pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent().changes.forEach { it.consume() } } },
    ) {
        Box(
            Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(start = 12.dp, end = 12.dp, bottom = 12.dp)
                .widthIn(max = 460.dp).fillMaxWidth()
                .graphicsLayer { translationY = size.height * (1f - shown.value); alpha = shown.value.coerceIn(0f, 1f) }
                .clip(shape).border(1.dp, Color.White.copy(alpha = 0.13f), shape),
        ) {
            BigQ(LocalAppearance.current.ink.flow, { cut.value }, { 0f }, still, Modifier.matchParentSize().clearAndSetSemantics {}, down = 46.dp)
            Column(Modifier.padding(start = 22.dp, end = 22.dp, top = 204.dp, bottom = 22.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Time for a new Qchat", style = displayStyle(30.sp, bold = true), color = Palette.Cream, modifier = Modifier.semantics { heading() })
                Text("This version is too old to use. Your chats stay on this phone.", color = Palette.Cream.copy(alpha = 0.76f), fontSize = 16.sp, lineHeight = 22.sp)
                Spacer(Modifier.height(4.dp))
                MarigoldButton("Update Qchat", Modifier.fillMaxWidth()) { openStore(context) }
            }
        }
    }
}

/** On top of the chats when there's a newer version: black, like the card on You. Once closed, it's back with the next version. */
@Composable
internal fun UpdateCard(modifier: Modifier = Modifier, onClose: () -> Unit) {
    val context = LocalContext.current
    val shape = RoundedCornerShape(22.dp)
    Row(
        modifier.fillMaxWidth().heightIn(min = 60.dp).clip(shape).background(Palette.Ink)
            .border(1.dp, Color.White.copy(alpha = if (isDark()) 0.13f else 0.06f), shape)
            .padding(start = 18.dp, end = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("A new Qchat is here", color = Palette.Cream, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
        Box(
            Modifier.height(35.dp).clip(CircleShape).background(Palette.Marigold)
                .clickable(role = Role.Button) { openStore(context) }.padding(horizontal = 16.dp),
            contentAlignment = Alignment.Center,
        ) { Text("Update", color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.SemiBold) }
        Box(Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClose), contentAlignment = Alignment.Center) {
            Icon(Glyphs.Close, contentDescription = "Not now", tint = Palette.Cream.copy(alpha = 0.76f), modifier = Modifier.size(18.dp))
        }
    }
}
