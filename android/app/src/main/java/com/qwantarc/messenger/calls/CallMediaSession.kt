package com.qwantarc.messenger.calls

import android.content.Context
import android.util.Log
import com.qwantarc.messenger.core.CallMedia
import com.twilio.audioswitch.AudioDevice
import io.livekit.android.AudioOptions
import io.livekit.android.ConnectOptions
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.RoomOptions
import io.livekit.android.audio.AudioSwitchHandler
import io.livekit.android.e2ee.E2EEManager
import io.livekit.android.e2ee.E2EEOptions
import io.livekit.android.e2ee.E2EEState
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.participant.AudioTrackPublishOptions
import io.livekit.android.room.participant.LocalParticipant
import io.livekit.android.room.participant.VideoTrackPublishOptions
import io.livekit.android.room.track.CameraPosition
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.LocalTrackPublication
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.RemoteTrackPublication
import io.livekit.android.room.track.RemoteVideoTrack
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoCodec
import io.livekit.android.room.track.VideoPreset169
import io.livekit.android.room.track.video.CameraCapturerUtils
import io.livekit.android.room.track.video.CameraCapturerWithSize
import io.livekit.android.util.flow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import livekit.org.webrtc.CameraVideoCapturer
import livekit.org.webrtc.FrameCryptor
import java.security.SecureRandom

/** What there is to see of a call, and who's talking. */
data class CallScene(
    /** Our own camera, while it's on. */
    val own: LocalVideoTrack? = null,
    /** It faces us, so we see ourselves as in a mirror. */
    val mirrored: Boolean = true,
    /** The others' cameras, by their device's name in the room. */
    val others: Map<String, RemoteVideoTrack> = emptyMap(),
    /** Whose voice is heard, by the same names; ours too. */
    val speaking: Set<String> = emptySet(),
    /** Which of the others talks, or did last. */
    val talker: String? = null,
)

/**
 * A call's sound and picture: the only code that talks to LiveKit. The core
 * says which room to be in, with what keys and with whom ([update]); this
 * connects, plays and shows the others, and sends our microphone and camera
 * once told to ([startSending]).
 *
 * Nothing is sent or played unencrypted. LiveKit attaches a track's
 * encryptor only after the track is connected, so the microphone is
 * published silent and the camera black, and let through once their
 * encryptors are there ([letThrough]); the same goes for each time LiveKit
 * reconnects.
 *
 * Used from the main thread.
 */
internal class CallMediaSession(
    private val context: Context,
    private val scene: MutableStateFlow<CallScene>,
    private val events: Events,
) {
    interface Events {
        fun onConnected(connected: Boolean)

        /** Someone's device left the room, or came back. */
        fun onPresence(identity: String, present: Boolean)

        /** LiveKit gave up on the room. */
        fun onRoomLost()

        /** Something from someone can't be decrypted (or can again). */
        fun onTrouble(trouble: Boolean)

        /** Our sound can't be encrypted, so none is sent. */
        fun onCannotSend()

        /** Our camera can't be used, or its picture can't be encrypted: it's off. */
        fun onCameraFailed()

        /** Our camera stopped, mostly because another app took it. */
        fun onCameraLost()

        /** Sound comes from the speaker now, or no longer does. */
        fun onSpeaker(on: Boolean)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val audio = AudioSwitchHandler(context).apply {
        loggingEnabled = false
        preferredDeviceList = AT_THE_EAR
        registerAudioDeviceChangeListener { _, selected ->
            scope.launch { events.onSpeaker(selected is AudioDevice.Speakerphone) }
        }
    }
    private val room: Room = LiveKit.create(
        context.applicationContext,
        // Each picture comes in the size it's shown at, and only while it's
        // shown; and none is made in a size nobody watches.
        options = RoomOptions(adaptiveStream = true, dynacast = true),
        overrides = LiveKitOverrides(audioOptions = AudioOptions(audioHandler = audio)),
    )
    private val keys = CallKeys()

    /** One change to the connection, or to what we publish, at a time. */
    private val connecting = Mutex()
    private var media: CallMedia? = null

    /** The token of the connection we have or are making. */
    private var connectedWith: String? = null
    private var sending = false
    private var muted = false
    private var microphone: LocalAudioTrack? = null
    private var camera: LocalVideoTrack? = null
    private var cameraJob: Job? = null
    private var switchJob: Job? = null

    /** Tracks that can't be decrypted, by LiveKit's id for them. */
    private val undecipherable = mutableSetOf<String>()
    private var troubleJob: Job? = null
    private var arrivalJob: Job? = null
    private var closed = false

    init {
        // With AES-GCM, its default: the one setting not given here, as naming
        // it takes LiveKit's protobuf classes.
        room.e2eeOptions = E2EEOptions(keyProvider = keys)
        scope.launch { room.events.collect { onEvent(it) } }
    }

    /** What the core says about the call now. */
    fun update(next: CallMedia) {
        if (closed) return
        val previous = media
        media = next
        installKeys(previous, next)
        if (next.token != connectedWith) {
            connectedWith = next.token
            scope.launch { connect(next) }
        } else {
            subscribe()
            showPictures()
        }
    }

    /** We're in the call: our microphone goes out, unless muted, and our camera, if it's on. */
    fun startSending() {
        if (sending || closed) return
        sending = true
        // Not connected yet: onConnected() will.
        if (room.state == Room.State.CONNECTED) publishSoon()
    }

    fun setMuted(value: Boolean) {
        muted = value
        letThrough()
    }

    /** Sound from the speaker, or not: what someone chose. */
    fun setSpeaker(on: Boolean) {
        val devices = audio.availableAudioDevices
        audio.selectDevice(if (on) devices.firstOrNull { it is AudioDevice.Speakerphone } else devices.firstOrNull { it !is AudioDevice.Speakerphone })
    }

    /** Where sound goes until someone chooses: out loud for video, at the ear for a voice call. A headset comes first either way. */
    fun setOutLoud(on: Boolean) {
        val wanted = if (on) OUT_LOUD else AT_THE_EAR
        if (audio.preferredDeviceList != wanted) audio.preferredDeviceList = wanted
    }

    /** Gets a view ready to show pictures of this call. */
    fun prepare(view: TextureViewRenderer) {
        if (!closed) room.initVideoRenderer(view)
    }

    /** Nothing goes out any more. */
    fun hush() {
        muted = true
        hold()
    }

    fun close() {
        if (closed) return
        closed = true
        scope.cancel()
        hold()
        camera?.let(::takeDown)
        camera = null
        scene.value = CallScene()
        room.disconnect()
        room.release()
    }

    // ---- our camera ----

    /** Whether there's a camera on the back as well. */
    val canFlip: Boolean by lazy {
        runCatching { CameraCapturerUtils.createCameraEnumerator(context).deviceNames.size > 1 }.getOrDefault(false)
    }

    /**
     * Turns our camera on or off. We see ourselves at once; the others do
     * once we're in the call and the picture is sure to be encrypted.
     */
    fun setCamera(on: Boolean) {
        if (closed || on == (camera != null)) return
        if (!on) {
            val track = camera ?: return
            forgetCamera()
            scope.launch { connecting.withLock { takeDown(track) } }
            return
        }
        val track = openCamera() ?: return events.onCameraFailed()
        camera = track
        cameraJob = scope.launch {
            track::options.flow.collect { options -> scene.update { it.copy(mirrored = options.position != CameraPosition.BACK) } }
        }
        scene.update { it.copy(own = track) }
        publishSoon()
    }

    fun flipCamera() {
        val track = camera ?: return
        track.switchCamera(position = if (track.options.position == CameraPosition.BACK) CameraPosition.FRONT else CameraPosition.BACK)
    }

    private fun openCamera(): LocalVideoTrack? = try {
        val options = LocalVideoTrackOptions(position = CameraPosition.FRONT, captureParams = VideoPreset169.H720.capture)
        room.localParticipant.createVideoTrack("camera", options).apply {
            // Black for the others until letThrough(); we see it all the same.
            enabled = false
            // Without pictures, the others would go on looking at the last one.
            (capturer as? CameraCapturerWithSize)?.cameraEventsDispatchHandler?.registerHandler(CameraLoss { cameraLost(this) })
            startCapture()
        }
    } catch (e: Exception) {
        Log.w(TAG, "couldn't open the camera", e)
        null
    } catch (e: NotImplementedError) {
        null // how LiveKit says there's no camera
    }

    private fun cameraLost(track: LocalVideoTrack) {
        scope.launch { if (camera === track) events.onCameraLost() }
    }

    private fun forgetCamera() {
        camera = null
        cameraJob?.cancel()
        scene.update { it.copy(own = null) }
    }

    private fun takeDown(track: LocalVideoTrack) {
        try {
            track.enabled = false
            room.localParticipant.unpublishTrack(track)
            track.stop()
            track.dispose()
        } catch (e: IllegalStateException) {
            Log.i(TAG, "the camera was gone already")
        }
    }

    // ---- connecting ----

    private suspend fun connect(to: CallMedia) = connecting.withLock {
        if (closed || connectedWith != to.token) return@withLock
        if (room.state != Room.State.DISCONNECTED) {
            hold()
            room.disconnect()
            microphone = null
        }
        try {
            // Only people the core knows are in the call get subscribed to.
            room.connect(to.url, to.token, ConnectOptions(autoSubscribe = false))
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "couldn't connect to the call: ${e.javaClass.simpleName}")
            if (!closed && connectedWith == to.token) events.onRoomLost()
            return@withLock
        }
        // The rest waits for RoomEvent.Connected: LiveKit isn't quite there
        // yet, and keeps what happens meanwhile to itself.
        noticeLoss()
    }

    private fun onConnected() {
        events.onConnected(true)
        room.remoteParticipants.keys.forEach { events.onPresence(it.value, true) }
        subscribe()
        showPictures()
        publishSoon()
    }

    private fun publishSoon() {
        scope.launch {
            connecting.withLock {
                publish()
                if (sending) noticeLoss()
            }
        }
    }

    /** Losing the room while [connecting] was held went unnoticed by [onEvent]. */
    private fun noticeLoss() {
        if (closed || connectedWith == null || room.state != Room.State.DISCONNECTED) return
        events.onConnected(false)
        events.onRoomLost()
    }

    private fun onEvent(event: RoomEvent) {
        when (event) {
            is RoomEvent.Connected -> onConnected()
            is RoomEvent.ParticipantConnected -> {
                event.participant.identity?.let { events.onPresence(it.value, true) }
                subscribe()
            }
            is RoomEvent.ParticipantDisconnected -> {
                event.participant.identity?.let { events.onPresence(it.value, false) }
                undecipherable.removeAll(event.participant.trackPublications.keys)
                reportTrouble()
                showPictures()
            }
            is RoomEvent.TrackPublished -> if (event.participant is LocalParticipant) letThrough() else subscribe()
            is RoomEvent.TrackUnpublished -> {
                undecipherable.remove(event.publication.sid)
                reportTrouble()
                showPictures()
            }
            is RoomEvent.TrackSubscribed, is RoomEvent.TrackUnsubscribed, is RoomEvent.TrackMuted, is RoomEvent.TrackUnmuted -> showPictures()
            is RoomEvent.ActiveSpeakersChanged -> {
                // The loudest comes first.
                val speaking = event.speakers.mapNotNull { it.identity?.value }.toSet()
                scene.update {
                    val talker = it.talker?.takeIf(speaking::contains) ?: speaking.firstOrNull { name -> name != media?.me?.identity }
                    it.copy(speaking = speaking, talker = talker ?: it.talker)
                }
            }
            // LiveKit may publish our tracks afresh, again without their
            // encryptors at first.
            is RoomEvent.Reconnecting -> {
                hold()
                events.onConnected(false)
            }
            is RoomEvent.Reconnected -> {
                events.onConnected(true)
                // Starting over, LiveKit says everyone left.
                room.remoteParticipants.keys.forEach { events.onPresence(it.value, true) }
                subscribe()
                showPictures()
                letThrough()
            }
            is RoomEvent.Disconnected -> if (!closed && !connecting.isLocked) {
                events.onConnected(false)
                events.onRoomLost()
            }
            is RoomEvent.TrackE2EEStateEvent -> onEncryptionState(event)
            else -> Unit
        }
    }

    private fun onEncryptionState(event: RoomEvent.TrackE2EEStateEvent) {
        val kind = event.publication.kind.name.lowercase()
        Log.i(TAG, "${if (event.participant is LocalParticipant) "sending" else "receiving"} $kind: ${event.state}")
        if (event.participant is LocalParticipant) return
        when (event.state) {
            E2EEState.OK, E2EEState.NEW, E2EEState.KEY_RATCHETED -> undecipherable.remove(event.publication.sid)
            else -> undecipherable.add(event.publication.sid)
        }
        reportTrouble()
    }

    /**
     * Only trouble that lasts: a frame or two may fail as keys change or
     * someone reconnects.
     */
    private fun reportTrouble() {
        if (undecipherable.isEmpty()) {
            troubleJob?.cancel()
            troubleJob = null
            events.onTrouble(false)
        } else if (troubleJob == null) {
            troubleJob = scope.launch {
                delay(TROUBLE_AFTER_MS)
                events.onTrouble(true)
            }
        }
    }

    /** Whom we hear and see: those the core says are in the call, except people we blocked. */
    private fun known(): Set<String> = media?.others.orEmpty().filterNot { it.blocked }.map { it.identity }.toSet()

    private fun subscribe() {
        val known = known()
        for ((identity, participant) in room.remoteParticipants) {
            val wanted = identity.value in known
            for (publication in participant.trackPublications.values) {
                val remote = publication as? RemoteTrackPublication ?: continue
                if (remote.isDesired != wanted) remote.setSubscribed(wanted)
            }
        }
        watchArrivals()
    }

    /** The cameras we have, from what LiveKit has of everyone now. */
    private fun showPictures() {
        val known = known()
        val cameras = buildMap {
            for ((identity, participant) in room.remoteParticipants) {
                if (identity.value !in known) continue
                val on = participant.trackPublications.values.firstOrNull { it.track is RemoteVideoTrack && !it.muted } ?: continue
                put(identity.value, on.track as RemoteVideoTrack)
            }
        }
        scene.update { it.copy(others = cameras) }
    }

    /** Whether someone's sound or picture we asked for isn't here. */
    private fun isMissingMedia(): Boolean = room.remoteParticipants.values.any { participant ->
        participant.trackPublications.values.any { it is RemoteTrackPublication && it.isDesired && it.track == null }
    }

    /**
     * Joining again after a lost network, LiveKit can get stuck without ever
     * bringing the others' sound, and doesn't notice. A new connection does.
     */
    private fun watchArrivals() {
        arrivalJob?.cancel()
        if (!isMissingMedia()) return
        arrivalJob = scope.launch {
            delay(ARRIVES_WITHIN_MS)
            if (closed || room.state != Room.State.CONNECTED || !isMissingMedia()) return@launch
            Log.w(TAG, "something of theirs never came: joining again")
            events.onConnected(false)
            events.onRoomLost()
        }
    }

    // ---- sending ----

    private suspend fun publish() {
        if (!sending || closed || room.state != Room.State.CONNECTED) return
        publishMicrophone()
        publishCamera()
    }

    private suspend fun publishMicrophone() {
        if (microphone != null) return
        try {
            val track = room.localParticipant.createAudioTrack("microphone")
            track.enabled = false
            microphone = track
            val published = room.localParticipant.publishAudioTrack(
                track,
                AudioTrackPublishOptions(audioBitrate = SPEECH_BITS_PER_SECOND, dtx = true, red = true),
            )
            letThrough()
            if (!published || encryptor(track) == null) {
                room.localParticipant.unpublishTrack(track)
                microphone = null
                events.onCannotSend()
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "couldn't send sound", e)
            microphone = null
            events.onCannotSend()
        }
    }

    private suspend fun publishCamera() {
        val track = camera ?: return
        if (publication(track) != null) return
        val published = try {
            room.localParticipant.publishVideoTrack(
                track,
                VideoTrackPublishOptions(
                    videoEncoding = VideoPreset169.H720.encoding,
                    simulcast = true,
                    videoCodec = VideoCodec.VP8.codecName,
                    backupCodec = null,
                    source = Track.Source.CAMERA,
                ),
            )
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "couldn't send the camera", e)
            false
        }
        // Turned off meanwhile: that takes it down.
        if (track !== camera || closed) return
        letThrough()
        // Losing the connection is dealt with as such.
        if (room.state != Room.State.CONNECTED || (published && isEncrypted(track))) return
        forgetCamera()
        takeDown(track)
        events.onCameraFailed()
    }

    /** Nothing goes out: silence, and black. */
    private fun hold() {
        microphone?.enabled = false
        camera?.enabled = false
    }

    /** Lets our sound and picture out, if they're sure to be encrypted. */
    private fun letThrough() {
        microphone?.let { it.enabled = isEncrypted(it) && !muted }
        camera?.let { it.enabled = isEncrypted(it) }
    }

    /** Whether all that leaves of a track is encrypted, with the key we send with now. */
    private fun isEncrypted(track: Track): Boolean = try {
        val encryptor = encryptor(track)
        encryptor?.keyIndex = keys.sendingIndex
        encryptor?.isEnabled == true && !hasSecondFormat(track)
    } catch (e: IllegalStateException) {
        false // just thrown away, as LiveKit reconnects
    }

    /**
     * LiveKit can send a camera in a second format as well. Ours goes out in
     * one only, so that what's checked here is all that leaves.
     */
    private fun hasSecondFormat(track: Track): Boolean =
        (publication(track)?.options as? VideoTrackPublishOptions)?.backupCodec != null

    private fun publication(track: Track): LocalTrackPublication? =
        room.localParticipant.trackPublications.values.firstOrNull { it.track === track } as? LocalTrackPublication

    /**
     * What encrypts a track of ours, as it's published now. LiveKit keeps
     * these to itself, and has no other way to change the key a track is
     * sent with.
     */
    private fun encryptor(track: Track): FrameCryptor? {
        val manager = room.e2eeManager ?: return null
        val published = publication(track) ?: return null
        return try {
            (CRYPTORS.get(manager) as Map<*, *>)[published.sid to room.localParticipant.identity] as FrameCryptor?
        } catch (e: Exception) {
            Log.w(TAG, "can't get at LiveKit's encryptors", e)
            null
        }
    }

    // ---- keys ----

    /**
     * Takes new keys on at once, so the others' sound goes on as they
     * switch, and sends with ours a second later, when everyone has it. The
     * old ones are overwritten after that.
     */
    private fun installKeys(previous: CallMedia?, next: CallMedia) {
        val index = next.keyIndex.toInt()
        (next.others + next.me).filterNot { it.blocked }.forEach { keys.install(it.identity, index, it.key) }
        val old = previous?.keyIndex?.toInt()
        if (old == null || previous.me.identity != next.me.identity) {
            switchJob?.cancel()
            keys.sendingIndex = index
            letThrough()
            return
        }
        if (old == index) return
        val before = (previous.others + previous.me).filterNot { it.blocked }.map { it.identity }
        switchJob?.cancel()
        switchJob = scope.launch {
            delay(SWITCH_AFTER_MS)
            keys.sendingIndex = index
            letThrough()
            Log.i(TAG, "sending with key $index")
        }
        scope.launch {
            delay(SWITCH_AFTER_MS + FORGET_AFTER_MS)
            // Unless the ring has come round to it.
            if (media?.keyIndex?.toInt() == old) return@launch
            val noise = ByteArray(32)
            before.forEach {
                SecureRandom().nextBytes(noise)
                keys.install(it, old, noise)
            }
        }
    }

    private companion object {
        const val TAG = "CallMedia"
        const val SPEECH_BITS_PER_SECOND = 32_000
        const val SWITCH_AFTER_MS = 1_000L
        const val FORGET_AFTER_MS = 5_000L
        const val TROUBLE_AFTER_MS = 5_000L
        const val ARRIVES_WITHIN_MS = 8_000L

        /** Like a phone: at the ear, unless something is plugged in. */
        val AT_THE_EAR = listOf(
            AudioDevice.BluetoothHeadset::class.java,
            AudioDevice.WiredHeadset::class.java,
            AudioDevice.Earpiece::class.java,
            AudioDevice.Speakerphone::class.java,
        )

        /** With the phone held out in front. */
        val OUT_LOUD = listOf(
            AudioDevice.BluetoothHeadset::class.java,
            AudioDevice.WiredHeadset::class.java,
            AudioDevice.Speakerphone::class.java,
            AudioDevice.Earpiece::class.java,
        )

        /** Checked with the LiveKit version in libs.versions.toml; look again when it changes. */
        val CRYPTORS: java.lang.reflect.Field by lazy {
            E2EEManager::class.java.getDeclaredField("frameCryptors").apply { isAccessible = true }
        }
    }
}

/** Told, on the camera's own thread, when it stops by itself. */
private class CameraLoss(private val lost: () -> Unit) : CameraVideoCapturer.CameraEventsHandler {
    override fun onCameraDisconnected() = lost()

    override fun onCameraError(error: String?) = lost()

    override fun onCameraFreezed(error: String?) = lost()

    override fun onCameraOpening(name: String?) = Unit

    override fun onFirstFrameAvailable() = Unit

    override fun onCameraClosed() = Unit
}
