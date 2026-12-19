package com.qwantarc.messenger.calls

import android.content.Context
import android.util.Log
import com.qwantarc.messenger.core.CallMedia
import com.twilio.audioswitch.AudioDevice
import io.livekit.android.AudioOptions
import io.livekit.android.ConnectOptions
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.audio.AudioSwitchHandler
import io.livekit.android.e2ee.E2EEManager
import io.livekit.android.e2ee.E2EEOptions
import io.livekit.android.e2ee.E2EEState
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room
import io.livekit.android.room.participant.AudioTrackPublishOptions
import io.livekit.android.room.participant.LocalParticipant
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.RemoteTrackPublication
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import livekit.org.webrtc.FrameCryptor
import java.security.SecureRandom

/**
 * A call's sound: the only code that talks to LiveKit. The core says which
 * room to be in, with what keys and with whom ([update]); this connects,
 * plays the others, and sends our microphone once told to ([startSending]).
 *
 * Nothing is sent or played unencrypted. LiveKit attaches a track's
 * encryptor only after the track is connected, so the microphone is
 * published silent, and let through once its encryptor is there
 * ([letSoundThrough]); the same goes for each time LiveKit reconnects.
 *
 * Used from the main thread.
 */
internal class CallMediaSession(context: Context, private val events: Events) {
    interface Events {
        fun onConnected(connected: Boolean)

        /** Someone's device left the room, or came back. */
        fun onPresence(identity: String, present: Boolean)

        /** LiveKit gave up on the room. */
        fun onRoomLost()

        /** Sound from someone can't be decrypted (or can again). */
        fun onTrouble(trouble: Boolean)

        /** Our sound can't be encrypted, so none is sent. */
        fun onCannotSend()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val audio = AudioSwitchHandler(context).apply {
        loggingEnabled = false
        // Like a phone: at the ear unless something is plugged in.
        preferredDeviceList = listOf(
            AudioDevice.BluetoothHeadset::class.java,
            AudioDevice.WiredHeadset::class.java,
            AudioDevice.Earpiece::class.java,
            AudioDevice.Speakerphone::class.java,
        )
    }
    private val room: Room = LiveKit.create(
        context.applicationContext,
        overrides = LiveKitOverrides(audioOptions = AudioOptions(audioHandler = audio)),
    )
    private val keys = CallKeys()

    /** One connection change at a time. */
    private val connecting = Mutex()
    private var media: CallMedia? = null

    /** The token of the connection we have or are making. */
    private var connectedWith: String? = null
    private var sending = false
    private var muted = false
    private var microphone: LocalAudioTrack? = null
    private var switchJob: Job? = null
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
        }
    }

    /** The call is answered: our microphone goes out, unless muted. */
    fun startSending() {
        if (sending || closed) return
        sending = true
        // Not connected yet: onConnected() will.
        if (room.state == Room.State.CONNECTED) publishSoon()
    }

    fun setMuted(value: Boolean) {
        muted = value
        letSoundThrough()
    }

    fun setSpeaker(on: Boolean) {
        val speaker = audio.availableAudioDevices.firstOrNull { it is AudioDevice.Speakerphone }
        audio.selectDevice(if (on) speaker else null)
    }

    fun close() {
        if (closed) return
        closed = true
        scope.cancel()
        microphone?.enabled = false
        room.disconnect()
        room.release()
    }

    // ---- connecting ----

    private suspend fun connect(to: CallMedia) = connecting.withLock {
        if (closed || connectedWith != to.token) return@withLock
        if (room.state != Room.State.DISCONNECTED) {
            silence()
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
        publishSoon()
    }

    private fun publishSoon() {
        scope.launch {
            connecting.withLock {
                publish()
                noticeLoss()
            }
        }
    }

    /** Losing the room while [connecting] was held went unnoticed by [onEvent]. */
    private fun noticeLoss() {
        if (closed || room.state != Room.State.DISCONNECTED) return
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
            is RoomEvent.ParticipantDisconnected -> event.participant.identity?.let {
                undecipherable.remove(it.value)
                events.onPresence(it.value, false)
                reportTrouble()
            }
            is RoomEvent.TrackPublished -> if (event.participant is LocalParticipant) letSoundThrough() else subscribe()
            // LiveKit may publish our track afresh, again without its
            // encryptor at first.
            is RoomEvent.Reconnecting -> {
                silence()
                events.onConnected(false)
            }
            is RoomEvent.Reconnected -> {
                events.onConnected(true)
                // Starting over, LiveKit says everyone left.
                room.remoteParticipants.keys.forEach { events.onPresence(it.value, true) }
                subscribe()
                letSoundThrough()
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
        val who = event.participant.identity?.value ?: return
        Log.i(TAG, "${if (event.participant is LocalParticipant) "sending" else "receiving"}: ${event.state}")
        if (event.participant is LocalParticipant) return
        when (event.state) {
            E2EEState.OK, E2EEState.NEW, E2EEState.KEY_RATCHETED -> undecipherable.remove(who)
            else -> undecipherable.add(who)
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

    private fun subscribe() {
        val known = media?.others.orEmpty().filterNot { it.blocked }.map { it.identity }.toSet()
        for ((identity, participant) in room.remoteParticipants) {
            val wanted = identity.value in known
            for (publication in participant.trackPublications.values) {
                val remote = publication as? RemoteTrackPublication ?: continue
                if (remote.isDesired != wanted) remote.setSubscribed(wanted)
            }
        }
        watchArrivals()
    }

    /** Whether someone's sound we asked for isn't here. */
    private fun isMissingSound(): Boolean = room.remoteParticipants.values.any { participant ->
        participant.trackPublications.values.any { it is RemoteTrackPublication && it.isDesired && it.track == null }
    }

    /**
     * Joining again after a lost network, LiveKit can get stuck without ever
     * bringing the others' sound, and doesn't notice. A new connection does.
     */
    private fun watchArrivals() {
        arrivalJob?.cancel()
        if (!isMissingSound()) return
        arrivalJob = scope.launch {
            delay(ARRIVES_WITHIN_MS)
            if (closed || room.state != Room.State.CONNECTED || !isMissingSound()) return@launch
            Log.w(TAG, "their sound never came: joining again")
            events.onConnected(false)
            events.onRoomLost()
        }
    }

    // ---- sending ----

    private suspend fun publish() {
        if (!sending || closed || microphone != null || room.state != Room.State.CONNECTED) return
        try {
            val track = room.localParticipant.createAudioTrack("microphone")
            track.enabled = false
            microphone = track
            val published = room.localParticipant.publishAudioTrack(
                track,
                AudioTrackPublishOptions(audioBitrate = SPEECH_BITS_PER_SECOND, dtx = true, red = true),
            )
            if (!published) {
                microphone = null
                events.onCannotSend()
                return
            }
            letSoundThrough()
            if (encryptor(track) == null) {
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

    private fun silence() {
        microphone?.enabled = false
    }

    /** Opens the microphone, if its sound is sure to be encrypted. */
    private fun letSoundThrough() {
        val track = microphone ?: return
        track.enabled = try {
            val encryptor = encryptor(track)
            encryptor?.keyIndex = keys.sendingIndex
            !muted && encryptor?.isEnabled == true
        } catch (e: IllegalStateException) {
            false // just thrown away, as LiveKit reconnects
        }
    }

    /**
     * What encrypts a track of ours, as it's published now. LiveKit keeps
     * these to itself, and has no other way to change the key a track is
     * sent with.
     */
    private fun encryptor(track: LocalAudioTrack): FrameCryptor? {
        val manager = room.e2eeManager ?: return null
        val own = room.localParticipant
        val published = own.trackPublications.values.firstOrNull { it.track === track } ?: return null
        return try {
            (CRYPTORS.get(manager) as Map<*, *>)[published.sid to own.identity] as FrameCryptor?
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
            letSoundThrough()
            return
        }
        if (old == index) return
        val before = (previous.others + previous.me).filterNot { it.blocked }.map { it.identity }
        switchJob?.cancel()
        switchJob = scope.launch {
            delay(SWITCH_AFTER_MS)
            keys.sendingIndex = index
            letSoundThrough()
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

        /** Checked with the LiveKit version in libs.versions.toml; look again when it changes. */
        val CRYPTORS: java.lang.reflect.Field by lazy {
            E2EEManager::class.java.getDeclaredField("frameCryptors").apply { isAccessible = true }
        }
    }
}
