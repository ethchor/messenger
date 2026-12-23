package com.qwantarc.messenger.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.media.AttachmentTray
import com.qwantarc.messenger.media.MediaLimits
import com.qwantarc.messenger.media.MediaSide
import com.qwantarc.messenger.media.RecentMedia
import com.qwantarc.messenger.media.Recents
import com.qwantarc.messenger.media.SnapCamera
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** The card for a chat's or a thread's composer, which sits right above it. */
@Composable
internal fun BoxScope.ComposerMediaSheet(tray: AttachmentTray, trayKey: String) {
    val pickers = LocalPickers.current
    DisposableEffect(tray) { onDispose { tray.panel = null } }
    MediaSheet(
        side = tray.panel,
        onSide = { tray.panel = it },
        free = tray.room,
        picked = tray.picked,
        onPicked = tray::toggle,
        onTaken = tray::addCapture,
        onSearch = {
            tray.panel = null
            pickers.pickPhotosAndVideos(trayKey)
        },
        onHeight = { tray.cardHeight = it },
    )
}

/**
 * The camera, or the newest photos and videos, in a card at the bottom of
 * the screen: where the keyboard would be. Dragged up, it grows to the whole
 * screen. The iPhone app's MediaSheet.swift is the same.
 */
@Composable
internal fun BoxScope.MediaSheet(
    /** What it shows; null closes it. */
    side: MediaSide?,
    onSide: (MediaSide?) -> Unit,
    /** How many more files fit. */
    free: Int,
    picked: List<Uri>,
    /** Tapped: in if it wasn't, out if it was. */
    onPicked: (Uri) -> Unit,
    onTaken: (File, Boolean) -> Unit,
    /** The phone's own picker, with its albums and search. */
    onSearch: () -> Unit,
    /** Goes on with what's picked. Null where it's in the message at once. */
    onNext: (() -> Unit)? = null,
    /** How much of the screen the small card takes, in pixels. */
    onHeight: (Float) -> Unit = {},
    /** Darkens what's behind it; a tap there closes it. */
    dims: Boolean = false,
) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val height = remember { Animatable(0f) }
    // What it showed last, while it goes away.
    var last by remember { mutableStateOf<MediaSide?>(null) }
    val shown = side ?: last
    var recording by remember { mutableStateOf(false) }
    val tellHeight by rememberUpdatedState(onHeight)
    DisposableEffect(Unit) { onDispose { tellHeight(0f) } }
    if (shown == null) return
    val top = WindowInsets.statusBars.getTop(density) + with(density) { 10.dp.toPx() }
    BoxWithConstraints(Modifier.matchParentSize()) {
        val full = constraints.maxHeight.toFloat()
        val small = full * 0.42f
        val large = max(full - top, small + 1f)
        val settling = remember { spring<Float>(dampingRatio = 0.88f, stiffness = 380f) }
        LaunchedEffect(side, full) {
            if (side != null) {
                last = side
                if (height.value < small) height.animateTo(small, settling)
            } else {
                height.animateTo(0f, tween(220))
                last = null
            }
        }
        LaunchedEffect(small) { snapshotFlow { min(height.value, small) }.collect { tellHeight(it) } }
        BackHandler(enabled = side != null) { if (!recording) onSide(null) }

        val flick = with(density) { 350.dp.toPx() }
        fun go(to: Float) = scope.launch { height.animateTo(to, settling) }
        fun moveBy(by: Float) = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            height.snapTo((height.value + by).coerceIn(if (recording) small else 0f, large))
        }
        fun settle(speed: Float) {
            val now = height.value
            when {
                speed < -flick -> go(large)
                speed > flick -> if (now > small * 1.15f || recording) go(small) else onSide(null)
                now < small * 0.6f && !recording -> onSide(null)
                now < (small + large) / 2 -> go(small)
                else -> go(large)
            }
        }
        // Scrolling the photos up makes the card grow first; pulling them down from their top makes it shrink.
        val withPhotos = remember(small, large) {
            object : NestedScrollConnection {
                private var moved = false

                override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                    if (source != NestedScrollSource.UserInput || available.y >= 0f || height.value >= large) return Offset.Zero
                    val by = min(-available.y, large - height.value)
                    moved = true
                    moveBy(by)
                    return Offset(0f, -by)
                }

                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                    if (source != NestedScrollSource.UserInput || available.y <= 0f) return Offset.Zero
                    moved = true
                    moveBy(-available.y)
                    return Offset(0f, available.y)
                }

                override suspend fun onPreFling(available: Velocity): Velocity {
                    if (!moved) return Velocity.Zero
                    moved = false
                    if (height.value >= large) return Velocity.Zero
                    settle(available.y)
                    return available
                }
            }
        }

        val grown = ((height.value - small) / (large - small)).coerceIn(0f, 1f)
        val dark = 0.32f * if (dims) (height.value / small).coerceIn(0f, 1f) else grown
        if (dark > 0f) {
            Box(
                Modifier.fillMaxSize().background(Color.Black.copy(alpha = dark))
                    .clickable(remember { MutableInteractionSource() }, indication = null, enabled = !recording) { if (dims) onSide(null) else go(small) },
            )
        }
        val edge = lerp(8.dp, 0.dp, grown)
        val bottomCorner = lerp(34.dp, 0.dp, grown)
        val photos = shown == MediaSide.Photos
        Box(
            Modifier
                .align(Alignment.BottomCenter)
                // Coming and going, it slides; only above its small size does it grow.
                .offset { IntOffset(0, (small - height.value).coerceAtLeast(0f).roundToInt()) }
                .fillMaxWidth()
                .height(with(density) { max(height.value, small).toDp() })
                .padding(start = edge, end = edge, bottom = edge)
                .clip(RoundedCornerShape(34.dp, 34.dp, bottomCorner, bottomCorner))
                .background(if (photos) tones().surface else Color.Black)
                .draggable(
                    rememberDraggableState { by -> moveBy(-by) },
                    Orientation.Vertical,
                    onDragStopped = { settle(it) },
                ),
        ) {
            if (photos) {
                PhotosSide(picked, free, onPicked, onClose = { onSide(null) }, onCamera = { onSide(MediaSide.Camera) }, onSearch, onNext, Modifier.nestedScroll(withPhotos))
            } else {
                CameraSide(
                    free,
                    onClose = { onSide(null) },
                    onPhotos = { onSide(MediaSide.Photos) },
                    onTaken = { file, video ->
                        // It lands above the composer: back to the small card, to see it there.
                        go(small)
                        onTaken(file, video)
                    },
                    onFilm = { go(large) },
                    onRecording = { recording = it },
                )
            }
            Box(
                Modifier.align(Alignment.TopCenter).padding(top = 8.dp).size(38.dp, 5.dp).clip(CircleShape)
                    .background(if (photos) tones().secondary.copy(alpha = 0.45f) else Color.White.copy(alpha = 0.95f)),
            )
        }
    }
}

// ---- the camera ----

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun BoxScope.CameraSide(
    free: Int,
    onClose: () -> Unit,
    onPhotos: () -> Unit,
    onTaken: (File, Boolean) -> Unit,
    onFilm: () -> Unit,
    onRecording: (Boolean) -> Unit,
) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val haptics = LocalHapticFeedback.current
    val call by Calls.ongoing.collectAsState()
    val callHasCamera = call?.camera == true
    var allowed by remember { mutableStateOf(Calls.hasCamera(context)) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = it }
    LaunchedEffect(Unit) { if (!allowed) ask.launch(Manifest.permission.CAMERA) }
    // Allowed in the settings meanwhile.
    LifecycleResumeEffect(Unit) {
        allowed = Calls.hasCamera(context)
        onPauseOrDispose {}
    }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(problem) {
        if (problem != null) {
            delay(4_000)
            problem = null
        }
    }
    val on = allowed && !callHasCamera
    val camera = remember(on) { SnapCamera(context, owner) }
    if (on) {
        DisposableEffect(camera) {
            camera.open()
            onDispose { camera.close() }
        }
    }
    LaunchedEffect(camera.recording) { onRecording(camera.recording) }
    DisposableEffect(Unit) { onDispose { onRecording(false) } }
    val askForSound = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (!it) problem = "Videos have no sound until you allow the microphone in Settings."
    }
    var focused by remember { mutableStateOf<Offset?>(null) }
    LaunchedEffect(focused) {
        if (focused != null) {
            delay(900)
            focused = null
        }
    }

    val ready = on && camera.state == SnapCamera.State.Ready
    val light by animateFloatAsState(if (!ready) 0f else if (camera.taking) 0.4f else 1f, tween(140), label = "picture")
    if (on) {
        AndroidView(
            factory = { camera.view },
            modifier = Modifier
                .fillMaxSize()
                .alpha(light)
                .pointerInput(camera) {
                    detectTapGestures { place ->
                        camera.focus(place.x, place.y)
                        focused = place
                    }
                }
                .transformable(rememberTransformableState { zoom, _, _ -> camera.zoom(zoom) }, canPan = { false }),
        )
    }
    focused?.let { place ->
        val half = with(LocalDensity.current) { 36.dp.toPx() }
        Box(
            Modifier.offset { IntOffset((place.x - half).roundToInt(), (place.y - half).roundToInt()) }
                .size(72.dp).border(1.5.dp, Palette.Marigold, RoundedCornerShape(10.dp)),
        )
    }
    when {
        callHasCamera -> NoPicture("Your call is using the camera.")
        !allowed -> NoPicture("To take photos and videos here, allow Messenger to use the camera.", "Open Settings") { openAppSettings(context) }
        camera.state == SnapCamera.State.Missing -> NoPicture("There’s no camera here.")
        camera.state == SnapCamera.State.Busy -> NoPicture("Something else is using the camera.")
    }

    // Close, how long it's been recording, and the rest.
    Row(Modifier.align(Alignment.TopCenter).fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
        if (!camera.recording) RoundGlass(Glyphs.Close, "Close", onClick = onClose) else Spacer(Modifier.size(40.dp))
        Spacer(Modifier.weight(1f))
        if (camera.recording) {
            Text(
                "${durationText(camera.recordedMs)} of ${durationText(SnapCamera.LONGEST_MS)}",
                fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = Color.White,
                modifier = Modifier.clip(CircleShape).background(Color(0xFFD93025)).padding(horizontal = 12.dp, vertical = 6.dp),
            )
        }
        Spacer(Modifier.weight(1f))
        if (ready && !camera.recording) {
            CameraMenu(camera, canFilm = call == null) {
                onFilm()
                camera.film(true)
                if (!Calls.hasMicrophone(context)) askForSound.launch(Manifest.permission.RECORD_AUDIO)
            }
        } else {
            Spacer(Modifier.size(40.dp))
        }
    }

    Column(
        Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = bottomRoom()),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        problem?.let {
            Text(
                it, fontSize = 13.5.sp, fontWeight = FontWeight.Medium, color = Color.White, textAlign = TextAlign.Center,
                modifier = Modifier.clip(RoundedCornerShape(16.dp)).background(Color.Black.copy(alpha = 0.6f)).padding(horizontal = 14.dp, vertical = 8.dp),
            )
        }
        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            if (!camera.recording) RoundGlass(Glyphs.Photos, "Photos", 46.dp, modifier = Modifier.align(Alignment.CenterStart), onClick = onPhotos)
            if (ready) {
                Shutter(films = camera.films, recording = camera.recording) {
                    if (free == 0) {
                        problem = "${MediaLimits.FILES} is the most in one message."
                        return@Shutter
                    }
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    when {
                        !camera.films -> camera.takePhoto { photo ->
                            if (photo != null) onTaken(photo, false) else problem = "The photo couldn’t be taken. Try again."
                        }
                        camera.recording -> camera.stopRecording()
                        else -> camera.startRecording(sound = Calls.hasMicrophone(context)) { video ->
                            if (video != null) onTaken(video, true) else problem = "The video couldn’t be recorded. Try again."
                        }
                    }
                }
            } else {
                Spacer(Modifier.size(78.dp))
            }
        }
    }
}

/** The flash, the other camera, and videos. */
@Composable
private fun CameraMenu(camera: SnapCamera, canFilm: Boolean, onFilm: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        RoundGlass(Glyphs.More, "Camera options") { open = true }
        PopMenu(expanded = open, onDismissRequest = { open = false }) {
            if (camera.hasFlash) {
                val t = tones()
                Row(
                    Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 10.dp).fillMaxWidth().height(40.dp)
                        .clip(CircleShape).background(t.text.copy(alpha = 0.08f)).padding(3.dp),
                ) {
                    for ((flash, icon, name) in FLASHES) {
                        val chosen = camera.flash == flash
                        Box(
                            Modifier.weight(1f).fillMaxHeight().clip(CircleShape)
                                .background(if (chosen) t.surface else Color.Transparent)
                                .clickable(role = Role.RadioButton) { camera.flash = flash }
                                .semantics { contentDescription = name; selected = chosen },
                            contentAlignment = Alignment.Center,
                        ) { Icon(icon, contentDescription = null, tint = t.text, modifier = Modifier.size(20.dp)) }
                    }
                }
            }
            if (camera.canFlip) {
                PopMenuItem("Switch camera", Glyphs.Flip, first = !camera.hasFlash) {
                    open = false
                    camera.flip()
                }
            }
            if (camera.films) {
                PopMenuItem("Take photo", Glyphs.Camera) {
                    open = false
                    camera.film(false)
                }
            } else if (canFilm) {
                // A call has the microphone.
                PopMenuItem("Record video", Glyphs.Video) {
                    open = false
                    onFilm()
                }
            }
        }
    }
}

private val FLASHES = listOf(
    Triple(SnapCamera.Flash.Off, Glyphs.BoltSlash, "Flash off"),
    Triple(SnapCamera.Flash.Auto, Glyphs.BoltAuto, "Automatic flash"),
    Triple(SnapCamera.Flash.On, Glyphs.Bolt, "Flash on"),
)

@Composable
private fun Shutter(films: Boolean, recording: Boolean, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val inner by animateDpAsState(if (recording) 32.dp else 62.dp, label = "shutter")
    val corner by animateDpAsState(if (recording) 8.dp else 31.dp, label = "corner")
    Box(
        Modifier.pressScale(source).size(78.dp).border(5.dp, Color.White.copy(alpha = 0.5f), CircleShape).clip(CircleShape)
            .clickable(source, indication = null, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = if (!films) "Take photo" else if (recording) "Stop recording" else "Start recording" },
        contentAlignment = Alignment.Center,
    ) { Box(Modifier.size(inner).clip(RoundedCornerShape(corner)).background(if (films) Color(0xFFFF453A) else Color.White)) }
}

/** Why there's no picture, and what can be done about it. */
@Composable
private fun BoxScope.NoPicture(words: String, action: String? = null, onAction: () -> Unit = {}) {
    Column(
        Modifier.align(Alignment.Center).padding(horizontal = 44.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(words, fontSize = 15.sp, color = Color.White.copy(alpha = 0.85f), textAlign = TextAlign.Center)
        if (action != null) MarigoldButton(action, onClick = onAction)
    }
}

// ---- the photos ----

@Composable
private fun BoxScope.PhotosSide(
    picked: List<Uri>,
    free: Int,
    onPicked: (Uri) -> Unit,
    onClose: () -> Unit,
    onCamera: () -> Unit,
    onSearch: () -> Unit,
    onNext: (() -> Unit)?,
    scrolls: Modifier,
) {
    val context = LocalContext.current
    val t = tones()
    val showToast = LocalShowToast.current
    // Looked at again whenever the app comes back: there may be new ones, or fewer allowed.
    var looks by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        looks++
        onPauseOrDispose {}
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { looks++ }
    val access = remember(looks) { Recents.access(context) }
    var asked by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (access == Recents.Access.None) ask.launch(Recents.permissions)
        asked = true
    }
    val media by produceState<List<RecentMedia>?>(null, looks) { value = if (access == Recents.Access.None) emptyList() else Recents.load(context) }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            RoundPlain(Glyphs.Close, "Close", onClose)
            Spacer(Modifier.weight(1f))
            if (access == Recents.Access.Some) {
                Text(
                    "Choose more", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = t.text,
                    modifier = Modifier.clip(CircleShape).clickable(role = Role.Button) { ask.launch(Recents.permissions) }.padding(horizontal = 12.dp, vertical = 10.dp),
                )
            }
        }
        val all = media
        if (access == Recents.Access.None && asked || all?.isEmpty() == true) {
            Column(
                Modifier.fillMaxWidth().weight(1f).padding(start = 44.dp, end = 44.dp, bottom = 60.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.CenterVertically),
            ) {
                Text(
                    if (access == Recents.Access.None) "To see your photos here, allow Messenger to show them. They stay on your phone until you send one." else "No photos or videos yet.",
                    fontSize = 15.sp, color = t.secondary, textAlign = TextAlign.Center,
                )
                if (access == Recents.Access.None) {
                    MarigoldButton("Choose photos", onClick = onSearch)
                    Text(
                        "Open Settings", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = t.text,
                        modifier = Modifier.clip(CircleShape).clickable(role = Role.Button) { openAppSettings(context) }.padding(horizontal = 14.dp, vertical = 10.dp),
                    )
                }
            }
        } else {
            LazyVerticalGrid(
                GridCells.Fixed(3),
                Modifier.fillMaxWidth().weight(1f).then(scrolls),
                contentPadding = PaddingValues(bottom = bottomRoom() + 60.dp),
                horizontalArrangement = Arrangement.spacedBy(2.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                items(all.orEmpty(), key = { it.id }) { one ->
                    PhotoTile(one, picked.indexOf(one.uri) + 1) {
                        if (free > 0 || one.uri in picked) onPicked(one.uri) else showToast("${MediaLimits.FILES} is the most in one message")
                    }
                }
            }
        }
    }
    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = bottomRoom())) {
        RoundGlass(Glyphs.Camera, "Camera", 46.dp, onClick = onCamera)
        if (onNext != null && picked.isNotEmpty()) {
            Box(Modifier.align(Alignment.Center)) { MarigoldButton("Next · ${picked.size}", onClick = onNext) }
        }
        RoundGlass(Glyphs.Search, "Search photos", 46.dp, Modifier.align(Alignment.CenterEnd), onSearch)
    }
}

/** One of the grid's; [order] is its place among those picked, or 0. */
@Composable
private fun PhotoTile(media: RecentMedia, order: Int, onClick: () -> Unit) {
    val context = LocalContext.current
    val side = with(LocalDensity.current) { 130.dp.roundToPx() }.coerceAtMost(360)
    val picture by produceState(Recents.keptThumbnail(media), media.uri) { if (value == null) value = Recents.thumbnail(context, media, side) }
    val shrink by animateFloatAsState(if (order > 0) 0.88f else 1f, spring(stiffness = 700f), label = "picked")
    val length = if (media.video && media.durationMs > 0) durationText(media.durationMs) else null
    Box(
        Modifier.aspectRatio(1f).background(tones().text.copy(alpha = 0.07f)).clickable(onClick = onClick).semantics(mergeDescendants = true) {
            role = Role.Checkbox
            selected = order > 0
            contentDescription = if (media.video) "Video" else "Photo"
        },
    ) {
        Box(Modifier.fillMaxSize().scale(shrink).clip(RoundedCornerShape(if (order > 0) 12.dp else 0.dp))) {
            picture?.let { Image(remember(it) { it.asImageBitmap() }, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize()) }
            if (length != null) {
                Text(
                    length, fontSize = 11.5.sp, fontWeight = FontWeight.SemiBold, color = Color.White,
                    modifier = Modifier.align(Alignment.BottomEnd).padding(5.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.5f)).padding(horizontal = 6.dp, vertical = 1.dp),
                )
            }
        }
        if (order > 0) {
            Box(
                Modifier.align(Alignment.TopEnd).padding(5.dp).size(24.dp).clip(CircleShape).background(Palette.Marigold).border(1.5.dp, Color.White, CircleShape),
                contentAlignment = Alignment.Center,
            ) { Text("$order", fontSize = 12.5.sp, fontWeight = FontWeight.Bold, color = Palette.Ink) }
        }
    }
}

/** Where the camera and the photos can be allowed after all. */
private fun openAppSettings(context: Context) {
    context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
}

// ---- buttons ----

/** Above the phone's own buttons, where it has them. */
@Composable
private fun bottomRoom(): Dp = with(LocalDensity.current) { max(14.dp.toPx(), WindowInsets.navigationBars.getBottom(this) + 2.dp.toPx()).toDp() }

/** A round see-through button, over a picture. */
@Composable
private fun RoundGlass(icon: ImageVector, label: String, size: Dp = 40.dp, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier.pressScale(source).size(size).clip(CircleShape).background(Color(0xFF1C1C1E).copy(alpha = 0.55f))
            .clickable(source, indication = null, role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(size * 0.48f)) }
}

/** The same on a plain page. */
@Composable
private fun RoundPlain(icon: ImageVector, label: String, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val t = tones()
    Box(
        Modifier.pressScale(source).size(40.dp).clip(CircleShape).background(t.text.copy(alpha = 0.08f))
            .clickable(source, indication = null, role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(icon, contentDescription = null, tint = t.text, modifier = Modifier.size(19.dp)) }
}
