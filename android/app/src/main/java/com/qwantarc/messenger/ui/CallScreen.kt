package com.qwantarc.messenger.ui

import android.os.Handler
import android.os.Looper
import android.util.Rational
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.qwantarc.messenger.AppViewModel
import com.qwantarc.messenger.R
import com.qwantarc.messenger.calls.CallScene
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.calls.OngoingCall
import com.qwantarc.messenger.core.CallEndReason
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.CallView
import com.qwantarc.messenger.core.ConversationKind
import com.qwantarc.messenger.core.ConversationSummary
import com.qwantarc.messenger.core.PersonProfile
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.track.VideoTrack
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import livekit.org.webrtc.RendererCommon
import livekit.org.webrtc.VideoSink
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.ln
import kotlin.math.roundToInt

/**
 * What a call may have to ask for first: the microphone, and for video the
 * camera. The activity provides it. Without the camera, a video call goes
 * ahead all the same, with ours off.
 */
interface CallActions {
    fun call(conversationId: String, video: Boolean)

    fun answer(callId: String, video: Boolean)

    fun turnCameraOn()
}

val LocalCallActions = staticCompositionLocalOf<CallActions?> { null }

private val HangUpRed = Color(0xFFE5484D)

/**
 * The app with a call over it: the call's own screen, or once that's put
 * away, a small card that floats over the app and brings it back.
 */
@Composable
fun WithCall(model: AppViewModel, content: @Composable () -> Unit) {
    val ongoing by Calls.ongoing.collectAsStateWithLifecycle()
    val call = ongoing
    Box(Modifier.fillMaxSize()) {
        content()
        WithFaces(model) {
            AnimatedVisibility(visible = call != null && !call.minimized, enter = fadeIn(), exit = fadeOut()) {
                // What it showed last, while it fades.
                var last by remember { mutableStateOf(call) }
                if (call != null) last = call
                MessengerTheme(model.appearance) { last?.let { CallScreen(it) } }
            }
            if (call != null && call.minimized) {
                MessengerTheme(model.appearance, systemBars = false) { CallCard(call) }
            }
        }
    }
}

/**
 * A call over the phone's lock screen, where it's all there is of the app.
 * While it rings, [named] is whether to say who's calling. Until it's known
 * who's who, there's only the ground.
 */
@Composable
fun CallOverLock(faces: Faces?, appearance: Appearance, named: Boolean) {
    val ongoing by Calls.ongoing.collectAsStateWithLifecycle()
    // What it showed last, while the page goes away.
    var last by remember { mutableStateOf(ongoing) }
    // The call they're on: there's nothing to keep about that one.
    var answered by remember { mutableStateOf<String?>(null) }
    ongoing?.let {
        last = it
        if (it.call.state == CallState.JOINING || it.call.state == CallState.ACTIVE) answered = it.call.id
    }
    WithFaces(faces ?: Faces()) {
        MessengerTheme(appearance, systemBars = false) {
            val call = last
            if (faces == null || call == null) HomeGround(Modifier.fillMaxSize())
            else CompositionLocalProvider(LocalNamed provides (call.call.id == answered || (named && !call.secret))) { CallScreen(call) }
        }
    }
}

/** Who's who in a call: people, their pictures, and the group. */
data class Faces(
    val profiles: Map<String, PersonProfile> = emptyMap(),
    val photos: Map<String, String> = emptyMap(),
    val groupPhotos: Map<String, String> = emptyMap(),
    /** By chat. */
    val groups: Map<String, ConversationSummary> = emptyMap(),
    val myName: String? = null,
)

@Composable
private fun WithFaces(model: AppViewModel, content: @Composable () -> Unit) {
    val state by model.state.collectAsStateWithLifecycle()
    val groups = remember(state.conversations) { state.conversations.filter { it.kind == ConversationKind.GROUP }.associateBy { it.id } }
    WithFaces(Faces(state.profiles, state.profilePhotos, state.groupPhotos, groups, state.account?.username), content)
}

/** For the names and faces in a call, which is dark. */
@Composable
private fun WithFaces(faces: Faces, content: @Composable () -> Unit) {
    CompositionLocalProvider(
        LocalProfiles provides faces.profiles,
        LocalProfilePhotos provides faces.photos,
        LocalGroupPhotos provides faces.groupPhotos,
        LocalGroups provides faces.groups,
        LocalMyName provides faces.myName,
        LocalForceDark provides true,
        content = content,
    )
}

/** Whether to say who's calling. */
private val LocalNamed = compositionLocalOf { true }

/** The groups we're in, by chat. */
private val LocalGroups = compositionLocalOf<Map<String, ConversationSummary>> { emptyMap() }

/** Who a call is with: the group, or the person. */
@Composable
private fun CallAvatar(ongoing: OngoingCall, size: Int) {
    val group = if (ongoing.call.isGroup) LocalGroups.current[ongoing.call.conversationId] else null
    if (group != null) ChatAvatar(group, size, stamp = true) else Avatar(ongoing.username ?: ongoing.name, size, stamp = true)
}

/** The app's own Q, where it isn't said who's calling. */
@Composable
private fun AppStamp(size: Int) {
    Box(Modifier.size(size.dp).clip(RoundedCornerShape((size / 3f).dp)).background(colorResource(R.color.ic_launcher_background)), contentAlignment = Alignment.Center) {
        // The icon keeps a wide margin for the phone to cut its shape from.
        Image(painterResource(R.drawable.ic_launcher_foreground), contentDescription = null, modifier = Modifier.requiredSize((size * 1.5f).dp))
    }
}

private enum class Look { Ringing, Voice, Video, Group }

@Composable
private fun CallScreen(ongoing: OngoingCall) {
    val scene by Calls.scene.collectAsStateWithLifecycle()
    val call = ongoing.call
    val ringing = call.state == CallState.RINGING
    // Back puts the call away; it doesn't end it.
    BackHandler { if (ongoing.isHere && !ringing) Calls.setMinimized(true) }
    val view = LocalView.current
    val stayOn = ongoing.hasVideo || ringing
    DisposableEffect(stayOn) {
        // Nobody touches the screen while they watch, or before they've
        // decided to answer.
        view.keepScreenOn = stayOn
        onDispose { view.keepScreenOn = false }
    }
    val look = when {
        ringing -> Look.Ringing
        !ongoing.isHere -> Look.Voice
        call.isGroup -> Look.Group
        ongoing.hasVideo -> Look.Video
        else -> Look.Voice
    }
    Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, indication = null) {}) {
        HomeGround(Modifier.matchParentSize())
        Crossfade(look, label = "call") { now ->
            when (now) {
                Look.Ringing -> RingingCall(ongoing)
                Look.Voice -> VoiceCall(ongoing)
                Look.Video -> VideoCall(ongoing, scene)
                Look.Group -> GroupCall(ongoing, scene)
            }
        }
    }
}

private val OngoingCall.isHere: Boolean
    get() = call.state == CallState.RINGING || call.state == CallState.CALLING || call.state == CallState.JOINING || call.state == CallState.ACTIVE

// ---- ringing, and a call with only sound ----

@Composable
private fun RingingCall(ongoing: OngoingCall) {
    val call = ongoing.call
    val actions = LocalCallActions.current
    Column(Modifier.fillMaxSize().systemBarsPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Who(ongoing, Modifier.weight(1f))
        Buttons {
            CallButton(if (call.isGroup) "Not now" else "Decline", Glyphs.HangUp, HangUpRed, Color.White) { Calls.end() }
            if (call.video) {
                CallButton("Voice only", Glyphs.Phone, tones().surface, tones().text) { actions?.answer(call.id, false) }
            }
            CallButton(if (call.isGroup) "Join" else "Answer", if (call.video) Glyphs.Video else Glyphs.Phone, Palette.Green, Palette.Ink) {
                actions?.answer(call.id, call.video)
            }
        }
    }
}

@Composable
private fun VoiceCall(ongoing: OngoingCall) {
    Column(Modifier.fillMaxSize().systemBarsPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.fillMaxWidth().padding(16.dp).height(46.dp)) {
            if (ongoing.isHere) RoundButton(Glyphs.Down, "Back to your chats") { Calls.setMinimized(true) }
        }
        Who(ongoing, Modifier.weight(1f)) {
            Notices(ongoing, Modifier.padding(top = 16.dp))
            if (ongoing.call.state == CallState.ACTIVE) {
                Spacer(Modifier.height(20.dp))
                CallCheck(key = ongoing.call.media?.keyIndex)
            }
        }
        if (ongoing.isHere) Controls(ongoing) else Spacer(Modifier.height(132.dp))
    }
}

/** Their face, their name, and what's happening. */
@Composable
private fun Who(ongoing: OngoingCall, modifier: Modifier = Modifier, more: @Composable () -> Unit = {}) {
    val t = tones()
    val named = LocalNamed.current
    Column(
        modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        if (named) CallAvatar(ongoing, size = 136) else AppStamp(size = 136)
        Spacer(Modifier.height(24.dp))
        Text(
            if (named) ongoing.name else "Qchat", style = displayStyle(34.sp), color = t.text, textAlign = TextAlign.Center,
            maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.semantics { heading() },
        )
        Spacer(Modifier.height(8.dp))
        // A screen reader says each change, but not every second of a timer.
        val ticking = ongoing.call.state == CallState.ACTIVE && ongoing.connected
        Text(
            fullStatus(ongoing), fontSize = 17.sp, color = t.secondary, textAlign = TextAlign.Center,
            modifier = if (ticking) Modifier else Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
        more()
    }
}

/** What's happening: a timer once you're talking. */
@Composable
private fun status(ongoing: OngoingCall): String {
    val call = ongoing.call
    return when (call.state) {
        CallState.CALLING -> "Calling…"
        CallState.RINGING -> when {
            !LocalNamed.current -> if (call.video) "Incoming video call" else "Incoming call"
            call.isGroup -> "${ongoing.startedBy} started a ${if (call.video) "video call" else "call"}"
            call.video -> "wants to video call"
            else -> "is calling you"
        }
        CallState.JOINING -> "Joining…"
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
}

/** The same, and in a call between two, that they've muted: why there's nothing to hear. */
@Composable
private fun fullStatus(ongoing: OngoingCall): String {
    val now = status(ongoing)
    val muted = ongoing.call.state == CallState.ACTIVE && ongoing.connected && !ongoing.call.isGroup && ongoing.people.singleOrNull()?.muted == true
    return if (muted) "$now · They're muted" else now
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

// ---- a 1:1 video call ----

/** Them over the whole screen, and us in a corner. What else there is goes away while you watch; a tap brings it back. */
@Composable
private fun VideoCall(ongoing: OngoingCall, scene: CallScene) {
    val theirs = ongoing.people.firstNotNullOfOrNull { scene.others[it.identity] }
    val calling = ongoing.call.state == CallState.CALLING
    val check = remember { mutableStateOf(false) }
    val controls = rememberControls(hides = theirs != null && !ongoing.asksForCamera && !check.value, Triple(ongoing.muted, ongoing.speaker, ongoing.camera))
    Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, indication = null, onClickLabel = "Show or hide the buttons") { controls.toggle() }) {
        when {
            theirs != null -> CallVideo(theirs, Modifier.fillMaxSize().background(Color.Black), keepsMost = true)
            // Nobody to look at yet but ourselves.
            calling && scene.own != null -> CallVideo(scene.own, Modifier.fillMaxSize().background(Color.Black), mirrored = scene.mirrored)
            else -> Who(ongoing, Modifier.fillMaxSize())
        }
        if (scene.own != null && !calling) {
            Box(Modifier.fillMaxSize().systemBarsPadding()) {
                Floating(
                    108.dp, 156.dp,
                    margins = if (controls.shown) PaddingValues(start = 14.dp, end = 14.dp, top = 80.dp, bottom = 152.dp) else PaddingValues(14.dp),
                    shape = RoundedCornerShape(20.dp), label = "You", onClick = controls::toggle,
                ) { CallVideo(scene.own, Modifier.fillMaxSize().background(Color.Black), mirrored = scene.mirrored) }
            }
        }
        Overlay(controls.shown, dimmed = theirs != null || (calling && scene.own != null), bar = { TopBar(ongoing, check, named = theirs != null || (calling && scene.own != null)) }) {
            Notices(ongoing, Modifier.padding(horizontal = 24.dp, vertical = 8.dp))
            Controls(ongoing)
        }
    }
}

/** The buttons over a picture: there when you need them. */
private class ControlsState(private val hides: () -> Boolean) {
    var shown by mutableStateOf(true)
        private set

    fun toggle() {
        shown = !shown || !hides()
    }

    fun hide() {
        if (hides()) shown = false
    }

    fun show() {
        shown = true
    }
}

/** They go away after a while, which starts over when one is [used]. */
@Composable
private fun rememberControls(hides: Boolean, used: Any): ControlsState {
    val context = LocalContext.current
    var may by remember { mutableStateOf(hides) }
    // A screen reader can't find what isn't there.
    may = hides && context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled != true
    val controls = remember { ControlsState { may } }
    LaunchedEffect(controls.shown, may, used) {
        if (!may) return@LaunchedEffect controls.show()
        if (controls.shown) {
            delay(5_000)
            controls.hide()
        }
    }
    return controls
}

/** The bar on top and what's at the bottom, over a picture. */
@Composable
private fun BoxScope.Overlay(shown: Boolean, dimmed: Boolean, bar: @Composable () -> Unit, bottom: @Composable () -> Unit) {
    // Dark enough to read white on, whatever the picture; the fade is past the
    // text.
    val dark = Color.Black.copy(alpha = 0.7f)
    val down = Brush.verticalGradient(0f to dark, 0.6f to Color.Black.copy(alpha = 0.5f), 1f to Color.Transparent)
    val up = Brush.verticalGradient(0f to Color.Transparent, 0.3f to Color.Black.copy(alpha = 0.5f), 1f to dark)
    AnimatedVisibility(shown, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
        Box(Modifier.fillMaxWidth().then(if (dimmed) Modifier.background(down).padding(bottom = 36.dp) else Modifier).statusBarsPadding()) { bar() }
    }
    AnimatedVisibility(shown, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut()) {
        Column(
            Modifier.fillMaxWidth().then(if (dimmed) Modifier.background(up).padding(top = 36.dp) else Modifier).navigationBarsPadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) { bottom() }
    }
}

@Composable
private fun TopBar(ongoing: OngoingCall, checking: MutableState<Boolean>, named: Boolean, detail: String? = null) {
    val t = tones()
    var check by checking
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            RoundButton(Glyphs.Down, "Back to your chats") { Calls.setMinimized(true) }
            Column(Modifier.weight(1f).padding(horizontal = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                if (named) {
                    Text(
                        ongoing.name, style = displayStyle(19.sp), color = t.text, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.semantics { heading() },
                    )
                    val now = fullStatus(ongoing)
                    Text(if (detail == null) now else "$detail · $now", fontSize = 13.5.sp, color = t.text.copy(alpha = 0.8f), maxLines = 1)
                }
            }
            if (ongoing.call.state == CallState.ACTIVE) {
                RoundButton(Glyphs.Lock, "End-to-end encrypted: check the call") { check = !check }
            } else {
                Spacer(Modifier.size(46.dp))
            }
        }
        AnimatedVisibility(check) {
            CallCheck(key = ongoing.call.media?.keyIndex, open = true, Modifier.padding(top = 10.dp).clip(RoundedCornerShape(20.dp)).background(t.home))
        }
    }
}

// ---- a group's call ----

private class Tile(
    val id: String,
    val name: String,
    val video: VideoTrack?,
    val mirrored: Boolean = false,
    val muted: Boolean = false,
    val speaking: Boolean = false,
    val isMe: Boolean = false,
)

/** Everyone in it, in tiles as big as fit. */
@Composable
private fun GroupCall(ongoing: OngoingCall, scene: CallScene) {
    val call = ongoing.call
    val myName = LocalMyName.current ?: "You"
    val people = ongoing.people
    val tiles = buildList {
        for (person in people) {
            add(
                Tile(
                    person.identity, person.username, scene.others[person.identity],
                    muted = person.muted, speaking = person.identity in scene.speaking && !person.muted,
                ),
            )
        }
        val me = call.media?.me?.identity
        add(Tile("me", myName, scene.own, mirrored = scene.mirrored, muted = ongoing.muted, speaking = me != null && me in scene.speaking && !ongoing.muted, isMe = true))
    }
    Column(Modifier.fillMaxSize().systemBarsPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        TopBar(ongoing, remember { mutableStateOf(false) }, named = true, detail = if (call.state == CallState.ACTIVE && people.isNotEmpty()) "${people.size + 1} people" else null)
        Tiles(tiles, Modifier.weight(1f).fillMaxWidth().padding(horizontal = 12.dp))
        if (call.state == CallState.ACTIVE && people.isEmpty()) {
            Text(
                "Nobody else is here yet. Everyone in ${ongoing.name} can join from the chat.",
                fontSize = 14.5.sp, color = tones().secondary, textAlign = TextAlign.Center,
                modifier = Modifier.padding(start = 32.dp, end = 32.dp, top = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        Notices(ongoing, Modifier.padding(start = 24.dp, end = 24.dp, top = 12.dp))
        Controls(ongoing)
    }
}

@Composable
private fun Tiles(tiles: List<Tile>, modifier: Modifier = Modifier) {
    BoxWithConstraints(modifier) {
        val columns = columnsFor(tiles.size, maxWidth.value, maxHeight.value)
        Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            tiles.chunked(columns).forEach { row ->
                Row(Modifier.weight(1f).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    row.forEach { tile -> key(tile.id) { TileView(tile, small = tiles.size > 6, Modifier.weight(1f).fillMaxHeight()) } }
                }
            }
        }
    }
}

/** How many tiles go side by side, for tiles closest to the shape of a face: a little taller than wide. */
internal fun columnsFor(tiles: Int, width: Float, height: Float): Int =
    (1..tiles.coerceAtLeast(1)).minBy { columns ->
        val rows = ceil(tiles / columns.toFloat())
        abs(ln((width / columns) / (height / rows) / 0.85f))
    }

@Composable
private fun TileView(tile: Tile, small: Boolean, modifier: Modifier = Modifier) {
    val t = tones()
    val shape = RoundedCornerShape(if (small) 18.dp else 26.dp)
    val ring by animateFloatAsState(if (tile.speaking) 1f else 0f, label = "speaking")
    val who = if (tile.isMe) "You" else LocalProfiles.current.nameOf(tile.name)
    Box(
        modifier
            .clip(shape)
            .background(t.surface)
            .border(3.dp, Palette.Green.copy(alpha = ring), shape)
            .clearAndSetSemantics {
                contentDescription = buildString {
                    append(who)
                    if (tile.muted) append(", muted")
                    if (tile.video != null) append(", camera on")
                    if (tile.speaking) append(", talking")
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Avatar(tile.name, size = if (small) 56 else 88, stamp = true)
        if (tile.video != null) CallVideo(tile.video, Modifier.fillMaxSize().padding(if (tile.speaking) 3.dp else 0.dp).clip(shape), mirrored = tile.mirrored)
        Row(
            Modifier.align(Alignment.BottomStart).padding(8.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f)).padding(horizontal = 10.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (tile.muted) {
                Icon(Glyphs.MicOff, contentDescription = null, tint = Color.White, modifier = Modifier.size(13.dp))
                Spacer(Modifier.width(5.dp))
            }
            Text(who, color = Color.White, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

// ---- what they share ----

/** What there is to say or ask about the call. */
@Composable
private fun Notices(ongoing: OngoingCall, modifier: Modifier = Modifier) {
    val blocked = ongoing.blocked
    val text = when {
        ongoing.notice != null -> ongoing.notice
        ongoing.trouble -> "Some of what they send can't be decrypted, so it isn't played"
        blocked.isNotEmpty() -> "You've blocked ${blocked.joinToString(" and ")}, who's in this call too. You won't hear or see them, but they can hear and see you."
        else -> null
    }
    if (text != null) {
        Text(
            text,
            color = Color(0xFF5A3E00), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center,
            modifier = modifier.widthIn(max = 420.dp).clip(RoundedCornerShape(20.dp)).background(Color(0xFFFFE3A3)).padding(horizontal = 16.dp, vertical = 10.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
    } else if (ongoing.asksForCamera) {
        AskForCamera(ongoing.name, modifier)
    }
}

/** They turned a voice call into a video call; it takes two. */
@Composable
private fun AskForCamera(name: String, modifier: Modifier = Modifier) {
    val t = tones()
    val actions = LocalCallActions.current
    Column(
        modifier.widthIn(max = 420.dp).clip(RoundedCornerShape(24.dp)).background(t.home).border(1.dp, t.line, RoundedCornerShape(24.dp))
            .padding(horizontal = 18.dp, vertical = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("$name turned on their camera. Turn yours on too?", fontSize = 15.sp, color = t.text, textAlign = TextAlign.Center)
        Row(Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("Not now", t.surface, t.text) { Calls.keepCameraOff() }
            Pill("Turn on", Palette.Marigold, Palette.Ink) { actions?.turnCameraOn() }
        }
    }
}

@Composable
private fun Pill(label: String, ground: Color, tint: Color, onClick: () -> Unit) {
    Box(
        Modifier.heightIn(min = 44.dp).clip(CircleShape).background(ground).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 20.dp),
        contentAlignment = Alignment.Center,
    ) { Text(label, color = tint, fontSize = 15.sp, fontWeight = FontWeight.SemiBold) }
}

/** The code to read out to each other. [key] changes with the call's keys, and the code with them. */
@Composable
private fun CallCheck(key: UInt?, open: Boolean = false, modifier: Modifier = Modifier) {
    val t = tones()
    var unfolded by remember { mutableStateOf(open) }
    var code by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(unfolded, key) { if (unfolded) code = Calls.check()?.code }
    val fold = if (open) Modifier else Modifier.clip(RoundedCornerShape(20.dp)).clickable(role = Role.Button) { unfolded = !unfolded }
    Column(
        modifier.border(1.dp, t.line, RoundedCornerShape(20.dp)).then(fold).heightIn(min = 48.dp).padding(horizontal = 18.dp, vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(Glyphs.Lock, contentDescription = null, tint = t.secondary, modifier = Modifier.size(13.dp))
            Spacer(Modifier.width(7.dp))
            Text("End-to-end encrypted", fontSize = 14.sp, color = t.secondary)
        }
        if (unfolded) {
            Text(code ?: "…", style = displayStyle(26.sp), color = t.text, modifier = Modifier.padding(top = 8.dp))
            Text(
                "Read it out: if everyone sees this code, nobody's in the middle. It changes as the call goes on.",
                fontSize = 13.sp, color = t.secondary, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 4.dp).width(250.dp),
            )
        }
    }
}

/** The buttons of a call you're in. The camera's turns a voice call into a video call, and back. */
@Composable
private fun Controls(ongoing: OngoingCall) {
    val actions = LocalCallActions.current
    Buttons {
        if (ongoing.camera && ongoing.canFlip) CallButton("Flip", Glyphs.Flip, tones().surface, tones().text) { Calls.flipCamera() }
        CallButton("Camera", Glyphs.Video, on = ongoing.camera) { if (ongoing.camera) Calls.setCamera(false) else actions?.turnCameraOn() }
        CallButton("Mute", Glyphs.MicOff, on = ongoing.muted) { Calls.setMuted(!ongoing.muted) }
        CallButton("Speaker", Glyphs.Speaker, on = ongoing.speaker) { Calls.setSpeaker(!ongoing.speaker) }
        CallButton(if (ongoing.call.isGroup) "Leave" else "Hang up", Glyphs.HangUp, HangUpRed, Color.White) { Calls.end() }
    }
}

@Composable
private fun Buttons(content: @Composable () -> Unit) {
    Row(
        Modifier.fillMaxWidth().widthIn(max = 520.dp).heightIn(min = 124.dp).padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 18.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) { content() }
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
            modifier.pressScale(source).size(60.dp).clip(CircleShape).background(ground)
                .clickable(interactionSource = source, indication = null, role = Role.Button, onClick = onClick)
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) { Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(26.dp)) }
        Spacer(Modifier.height(7.dp))
        // The button says it already.
        Text(label, fontSize = 12.5.sp, color = tones().text.copy(alpha = 0.75f), maxLines = 1, modifier = Modifier.clearAndSetSemantics {})
    }
}

/**
 * A camera's picture, filling its place. There's nothing to see of it until
 * the first one comes. Filling cuts off what doesn't fit, which leaves little
 * of a wide picture on a tall screen: with [keepsMost], most of it stays,
 * between bars.
 */
@Composable
private fun CallVideo(track: VideoTrack, modifier: Modifier = Modifier, mirrored: Boolean = false, keepsMost: Boolean = false) {
    key(track) {
        var hasPicture by remember { mutableStateOf(false) }
        val alpha by animateFloatAsState(if (hasPicture) 1f else 0f, label = "picture")
        Box(modifier.alpha(alpha), contentAlignment = Alignment.Center) {
            AndroidView(
                factory = { context ->
                    TextureViewRenderer(context).apply {
                        Calls.prepare(this)
                        setScalingType(if (keepsMost) RendererCommon.ScalingType.SCALE_ASPECT_BALANCED else RendererCommon.ScalingType.SCALE_ASPECT_FILL)
                        addFrameListener({ post { hasPicture = true } }, 0f)
                        track.addRenderer(this)
                    }
                },
                update = { it.setMirror(mirrored) },
                onRelease = {
                    track.removeRenderer(it)
                    it.release()
                },
                modifier = if (keepsMost) Modifier else Modifier.fillMaxSize(),
            )
        }
    }
}

// ---- put away ----

/** The call, put away: tap to come back to it, drag it out of the way. */
@Composable
private fun CallCard(ongoing: OngoingCall) {
    val scene by Calls.scene.collectAsStateWithLifecycle()
    val video = ongoing.people.firstNotNullOfOrNull { scene.others[it.identity] }
    val picture = video ?: scene.own
    val margins = PaddingValues(start = 12.dp, end = 12.dp, top = 12.dp, bottom = 96.dp)
    val open = { Calls.setMinimized(false) }
    Box(Modifier.fillMaxSize().systemBarsPadding()) {
        if (picture != null) {
            Floating(112.dp, 164.dp, margins, RoundedCornerShape(22.dp), "Back to the call with ${ongoing.name}", open) {
                CallVideo(picture, Modifier.fillMaxSize().background(Color.Black), mirrored = video == null && scene.mirrored)
                Text(
                    status(ongoing), color = Color.White, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1,
                    modifier = Modifier.align(Alignment.BottomCenter).padding(8.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f)).padding(horizontal = 9.dp, vertical = 3.dp),
                )
            }
        } else {
            Floating(188.dp, 52.dp, margins, CircleShape, "Back to the call with ${ongoing.name}", open) {
                Row(Modifier.fillMaxSize().background(Palette.Green).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Glyphs.Phone, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(17.dp))
                    Spacer(Modifier.width(9.dp))
                    Text(
                        ongoing.name, color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.SemiBold,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(status(ongoing), color = Palette.Ink, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1)
                }
            }
        }
    }
}

// ---- over other apps ----

/**
 * What the system's own small window over other apps shows of a call: their
 * picture, or else ours, or who it's with. In a group, whoever talks.
 */
private class Floats(ongoing: OngoingCall, scene: CallScene) {
    /** In a group; between two, there's no doubt about who. */
    val person = ongoing.people.takeIf { ongoing.call.isGroup }?.let { people ->
        people.firstOrNull { it.identity == scene.talker } ?: people.firstOrNull { it.identity in scene.others } ?: people.firstOrNull()
    }
    private val theirs = if (ongoing.call.isGroup) scene.others[person?.identity] else ongoing.people.firstNotNullOfOrNull { scene.others[it.identity] }
    val isOurs = theirs == null
    val picture: VideoTrack? = theirs ?: scene.own.takeIf { person == null }
}

/** Keeps [shaped] told what shape that window should have: the picture's. Null while there's no call to take along. */
@Composable
fun FloatingShape(shaped: (Rational?) -> Unit) {
    val ongoing by Calls.ongoing.collectAsStateWithLifecycle()
    val scene by Calls.scene.collectAsStateWithLifecycle()
    val call = ongoing
    // It stays up for a moment to say how it ended.
    val picture = call?.let { Floats(it, scene).picture }
    val comesAlong = call != null && call.call.state != CallState.RINGING
    DisposableEffect(comesAlong, picture) {
        shaped(if (!comesAlong) null else if (picture == null) Rational(1, 1) else Rational(9, 16))
        val main = Handler(Looper.getMainLooper())
        var last: Rational? = null
        val watch = VideoSink { frame ->
            // Past these, it would be a sliver.
            val shape = Rational(frame.rotatedWidth, frame.rotatedHeight).coerceIn(Rational(9, 16), Rational(16, 9))
            if (shape != last) main.post { shaped(shape) }
            last = shape
        }
        if (comesAlong) picture?.addRenderer(watch)
        onDispose {
            main.removeCallbacksAndMessages(null)
            picture?.removeRenderer(watch)
        }
    }
}

/** The app while its call is all there is of it, in that window. It gets no touches. */
@Composable
fun FloatingCall(model: AppViewModel) {
    val ongoing by Calls.ongoing.collectAsStateWithLifecycle()
    val scene by Calls.scene.collectAsStateWithLifecycle()
    WithFaces(model) {
        MessengerTheme(model.appearance, systemBars = false) {
            Box(Modifier.fillMaxSize()) {
                HomeGround(Modifier.matchParentSize())
                val call = ongoing ?: return@Box
                val floats = Floats(call, scene)
                val name = floats.person?.username
                if (floats.picture != null) {
                    CallVideo(floats.picture, Modifier.fillMaxSize().background(Color.Black), mirrored = floats.isOurs && scene.mirrored)
                    val label = if (floats.isOurs) status(call) else name?.let { LocalProfiles.current.nameOf(it) }
                    if (label != null) {
                        Text(
                            label, color = Color.White, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.align(Alignment.BottomCenter).padding(8.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.55f)).padding(horizontal = 9.dp, vertical = 3.dp),
                        )
                    }
                } else {
                    Someone(call, name)
                }
            }
        }
    }
}

/** No picture: who it's with, or in a group [person], and how long it's been, as big as fits. */
@Composable
private fun Someone(ongoing: OngoingCall, person: String?) {
    val t = tones()
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val side = minOf(maxWidth, maxHeight)
        val size = with(LocalDensity.current) { { share: Float -> (side * share).toSp() } }
        Column(Modifier.fillMaxSize().padding(horizontal = side * 0.06f), Arrangement.Center, Alignment.CenterHorizontally) {
            val face = (side.value * 0.46f).roundToInt()
            if (person != null) Avatar(person, face, stamp = true) else CallAvatar(ongoing, face)
            Text(
                person?.let { LocalProfiles.current.nameOf(it) } ?: ongoing.name, color = t.text, fontSize = size(0.1f), lineHeight = size(0.13f), fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = side * 0.06f),
            )
            Text(status(ongoing), color = t.secondary, fontSize = size(0.085f), lineHeight = size(0.11f), maxLines = 1, modifier = Modifier.padding(top = side * 0.02f))
        }
    }
}

/** Floats over what's behind it, from corner to corner as it's dragged. It starts at the top right. */
@Composable
private fun Floating(
    width: Dp,
    height: Dp,
    margins: PaddingValues,
    shape: Shape,
    label: String,
    onClick: () -> Unit,
    content: @Composable BoxScope.() -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxSize().padding(margins)) {
        val density = LocalDensity.current
        val roomX = (constraints.maxWidth - with(density) { width.toPx() }).coerceAtLeast(1f)
        val roomY = (constraints.maxHeight - with(density) { height.toPx() }).coerceAtLeast(1f)
        // As shares of the room there is, so it keeps its corner when that changes.
        val place = remember { Animatable(Offset(1f, 0f), Offset.VectorConverter) }
        val scope = rememberCoroutineScope()
        Box(
            Modifier
                .offset { IntOffset((place.value.x * roomX).roundToInt(), (place.value.y * roomY).roundToInt()) }
                .size(width, height)
                .shadow(10.dp, shape)
                .clip(shape)
                .pointerInput(roomX, roomY) {
                    detectDragGestures(
                        onDragEnd = {
                            scope.launch { place.animateTo(Offset(place.value.x.roundToInt().toFloat(), place.value.y.roundToInt().toFloat()), spring()) }
                        },
                    ) { change, by ->
                        change.consume()
                        val to = Offset((place.value.x + by.x / roomX).coerceIn(0f, 1f), (place.value.y + by.y / roomY).coerceIn(0f, 1f))
                        scope.launch { place.snapTo(to) }
                    }
                }
                .clickable(role = Role.Button, onClick = onClick)
                .semantics { contentDescription = label },
            content = content,
        )
    }
}

// ---- in the chat ----

/** Under a chat's header: a call going on there without us. */
@Composable
internal fun GoingOn(call: CallView, onJoin: () -> Unit) {
    val here = call.state == CallState.OPEN
    Row(
        Modifier.padding(start = 14.dp, end = 14.dp, bottom = 4.dp).fillMaxWidth().heightIn(min = 48.dp).clip(CircleShape).background(Palette.Green)
            .then(if (here) Modifier.clickable(role = Role.Button, onClick = onJoin) else Modifier)
            .padding(start = 18.dp, end = 6.dp, top = 5.dp, bottom = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (call.video) Glyphs.Video else Glyphs.Phone, contentDescription = null, tint = Palette.Ink, modifier = Modifier.size(18.dp))
        Spacer(Modifier.width(10.dp))
        val what = if (call.video) "Video call" else "Call"
        Text(
            if (here) "$what going on" else "You're on this call on another device",
            color = Palette.Ink, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, modifier = Modifier.weight(1f),
        )
        if (here) {
            Box(Modifier.height(38.dp).clip(CircleShape).background(Palette.Ink).padding(horizontal = 18.dp), contentAlignment = Alignment.Center) {
                Text("Join", color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}
