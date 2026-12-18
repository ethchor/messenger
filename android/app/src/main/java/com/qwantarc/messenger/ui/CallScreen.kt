package com.qwantarc.messenger.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.calls.OngoingCall
import com.qwantarc.messenger.core.CallEndReason
import com.qwantarc.messenger.core.CallState
import kotlinx.coroutines.delay

/** Starting and answering calls, which may have to ask for the microphone first. The activity provides it. */
interface CallActions {
    fun call(conversationId: String)

    fun answer(callId: String)
}

val LocalCallActions = staticCompositionLocalOf<CallActions?> { null }

private val HangUpRed = Color(0xFFE5484D)

/**
 * The app with a call over it: the call's own screen, or once that's put
 * away, a bar along the top to bring it back.
 */
@Composable
fun WithCall(model: AppViewModel, content: @Composable () -> Unit) {
    val ongoing by Calls.ongoing.collectAsStateWithLifecycle()
    val state by model.state.collectAsStateWithLifecycle()
    val call = ongoing
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            val bar = call != null && call.minimized
            if (call != null && bar) CallBar(call) { Calls.setMinimized(false) }
            Box(Modifier.weight(1f).then(if (bar) Modifier.consumeWindowInsets(WindowInsets.statusBars) else Modifier)) { content() }
        }
        AnimatedVisibility(visible = call != null && !call.minimized, enter = fadeIn(), exit = fadeOut()) {
            // What it showed last, while it fades.
            var last by remember { mutableStateOf(call) }
            if (call != null) last = call
            CompositionLocalProvider(
                LocalProfiles provides state.profiles,
                LocalProfilePhotos provides state.profilePhotos,
                LocalForceDark provides true,
            ) {
                MessengerTheme(model.appearance) { last?.let { CallScreen(it) } }
            }
        }
    }
}

@Composable
private fun CallScreen(ongoing: OngoingCall) {
    val t = tones()
    val call = ongoing.call
    val ringing = call.state == CallState.RINGING
    val here = ringing || call.state == CallState.CALLING || call.state == CallState.ACTIVE
    // Back puts the call away; it doesn't end it.
    BackHandler { if (here && !ringing) Calls.setMinimized(true) }
    Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, indication = null) {}) {
        HomeGround(Modifier.matchParentSize())
        Column(
            Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(Modifier.fillMaxWidth().padding(16.dp).height(46.dp)) {
                if (here && !ringing) RoundButton(Glyphs.Down, "Back to your chats") { Calls.setMinimized(true) }
            }
            Column(
                Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Avatar(ongoing.name, size = 136, stamp = true)
                Spacer(Modifier.height(24.dp))
                Text(
                    ongoing.name, style = displayStyle(34.sp), color = t.text, textAlign = TextAlign.Center,
                    maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.semantics { heading() },
                )
                Spacer(Modifier.height(8.dp))
                CallStatus(ongoing)
                if (ongoing.trouble) {
                    Spacer(Modifier.height(16.dp))
                    Text(
                        "Some sound can't be decrypted, so it isn't played",
                        color = Color(0xFF5A3E00), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center,
                        modifier = Modifier.clip(RoundedCornerShape(20.dp)).background(Color(0xFFFFE3A3)).padding(horizontal = 16.dp, vertical = 10.dp)
                            .semantics { liveRegion = LiveRegionMode.Polite },
                    )
                }
                if (call.state == CallState.ACTIVE) {
                    Spacer(Modifier.height(20.dp))
                    CallCheck(key = call.media?.keyIndex)
                }
            }
            CallControls(ongoing, here, ringing)
        }
    }
}

/** What's happening: a timer once you're talking. */
@Composable
private fun CallStatus(ongoing: OngoingCall) {
    val t = tones()
    val call = ongoing.call
    val text = when (call.state) {
        CallState.CALLING -> "Calling…"
        CallState.RINGING -> "is calling you"
        CallState.ACTIVE -> if (ongoing.connected) callLength(call.answeredAtMs) else "Connecting…"
        CallState.ELSEWHERE -> "Answered on another device"
        else -> when (call.endReason) {
            CallEndReason.DECLINED -> "Declined"
            CallEndReason.BUSY -> "On another call"
            CallEndReason.NO_ANSWER -> "No answer"
            CallEndReason.MISSED -> "Missed"
            else -> "Call ended"
        }
    }
    Text(text, fontSize = 17.sp, color = t.secondary, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
}

/** "0:42", ticking. */
@Composable
private fun callLength(since: Long?): String {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(since) {
        while (true) {
            now = System.currentTimeMillis()
            delay(1_000 - now % 1_000)
        }
    }
    val seconds = ((now - (since ?: now)) / 1_000).coerceAtLeast(0)
    val (hours, minutes) = seconds / 3600 to seconds / 60 % 60
    return if (hours > 0) "%d:%02d:%02d".format(hours, minutes, seconds % 60) else "%d:%02d".format(minutes, seconds % 60)
}

/** The code to read out to each other. [key] changes with the call's keys, and the code with them. */
@Composable
private fun CallCheck(key: UInt?) {
    val t = tones()
    var open by remember { mutableStateOf(false) }
    var code by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(open, key) { if (open) code = Calls.check()?.code }
    Column(
        Modifier.clip(RoundedCornerShape(20.dp)).border(1.dp, t.line, RoundedCornerShape(20.dp)).clickable(role = Role.Button) { open = !open }
            .heightIn(min = 48.dp).padding(horizontal = 18.dp, vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(Glyphs.Lock, contentDescription = null, tint = t.secondary, modifier = Modifier.size(13.dp))
            Spacer(Modifier.width(7.dp))
            Text("End-to-end encrypted", fontSize = 14.sp, color = t.secondary)
        }
        if (open) {
            Text(code ?: "…", style = displayStyle(26.sp), color = t.text, modifier = Modifier.padding(top = 8.dp))
            Text(
                "Read it out: if you both see this code, nobody's in the middle. It changes as the call goes on.",
                fontSize = 13.sp, color = t.secondary, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 4.dp).width(250.dp),
            )
        }
    }
}

@Composable
private fun CallControls(ongoing: OngoingCall, here: Boolean, ringing: Boolean) {
    val actions = LocalCallActions.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = 132.dp).padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        when {
            !here -> Unit
            ringing -> {
                CallButton("Decline", Glyphs.HangUp, HangUpRed, Color.White) { Calls.end() }
                CallButton("Answer", Glyphs.Phone, Palette.Green, Palette.Ink) { actions?.answer(ongoing.call.id) }
            }
            else -> {
                CallButton("Mute", Glyphs.MicOff, on = ongoing.muted) { Calls.setMuted(!ongoing.muted) }
                CallButton("Hang up", Glyphs.HangUp, HangUpRed, Color.White) { Calls.end() }
                CallButton("Speaker", Glyphs.Speaker, on = ongoing.speaker) { Calls.setSpeaker(!ongoing.speaker) }
            }
        }
    }
}

/** A switch: filled while it's on. */
@Composable
private fun CallButton(label: String, icon: ImageVector, on: Boolean, onClick: () -> Unit) {
    val t = tones()
    CallButton(label, icon, if (on) t.text else t.surface, if (on) t.home else t.text, Modifier.semantics { selected = on }, onClick)
}

@Composable
private fun CallButton(label: String, icon: ImageVector, ground: Color, tint: Color, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            modifier.pressScale(source).size(72.dp).clip(CircleShape).background(ground)
                .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onClick)
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) { Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(30.dp)) }
        Spacer(Modifier.height(8.dp))
        // The button says it already.
        Text(label, fontSize = 13.sp, color = tones().secondary, modifier = Modifier.semantics(mergeDescendants = true) { contentDescription = "" })
    }
}

/** The call, put away: tap to come back to it. */
@Composable
private fun CallBar(ongoing: OngoingCall, onOpen: () -> Unit) {
    val call = ongoing.call
    val status = if (call.state == CallState.ACTIVE) callLength(call.answeredAtMs) else "Calling…"
    Row(
        Modifier.fillMaxWidth().background(Palette.Green).clickable(onClickLabel = "Open the call", role = Role.Button, onClick = onOpen)
            .statusBarsPadding().heightIn(min = 48.dp).padding(horizontal = 18.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Glyphs.Phone, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(17.dp))
        Spacer(Modifier.width(10.dp))
        Text(
            ongoing.name, color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.SemiBold,
            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
        )
        Text(status, color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.Medium)
    }
}
