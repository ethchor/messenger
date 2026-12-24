package com.qwantarc.messenger.calls

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.os.PowerManager
import android.util.Log
import android.view.KeyEvent
import androidx.core.content.ContextCompat
import com.qwantarc.messenger.AppVisibility
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.core.CallEndReason
import com.qwantarc.messenger.core.CallPerson
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.CallView
import com.qwantarc.messenger.core.ChatCheck
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.MessengerException
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.ui.nameOf
import io.livekit.android.renderer.TextureViewRenderer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** The call on this phone, as the screens show it. */
data class OngoingCall(
    val call: CallView,
    /** What to call who it's with, or the group it's in. */
    val name: String,
    /** The username of who it's with; none in a group. */
    val username: String?,
    /** What to call who started it. */
    val startedBy: String,
    /** The chat is locked: outside the app, nothing says whose call it is. */
    val secret: Boolean = false,
    val connected: Boolean = false,
    val muted: Boolean = false,
    /** Sound comes from the speaker. */
    val speaker: Boolean = false,
    /** We want our camera on. It's off all the same while the call can't be seen. */
    val camera: Boolean = false,
    /** The camera has another side to turn to. */
    val canFlip: Boolean = false,
    /** Something of theirs can't be decrypted. */
    val trouble: Boolean = false,
    /** Their camera went on in a voice call: shall ours? */
    val asksForCamera: Boolean = false,
    /** What went wrong, said on the call itself. */
    val notice: String? = null,
    /** Out of the way, as a small card over the app. */
    val minimized: Boolean = false,
) {
    /** Everyone else in it, except people we blocked. */
    val people: List<CallPerson> get() = call.media?.others.orEmpty().filterNot { it.blocked }

    /** In it too, and they hear us, though we don't hear them. */
    val blocked: List<String> get() = call.media?.others.orEmpty().filter { it.blocked }.map { it.username }.distinct()

    /** Somebody's camera is on: it shows as a video call, for as long as one is. */
    val hasVideo: Boolean get() = camera || people.any { it.camera }
}

/**
 * Calls on this phone, one at a time, for as long as the process lives: a
 * call goes on when the screens are gone. The core decides everything about
 * the call; this follows it with sound, pictures, ringing and a notification.
 */
object Calls {
    private const val TAG = "Calls"
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val _ongoing = MutableStateFlow<OngoingCall?>(null)
    val ongoing: StateFlow<OngoingCall?> = _ongoing.asStateFlow()
    private val _scene = MutableStateFlow(CallScene())

    /** Its pictures, and who's talking. */
    val scene: StateFlow<CallScene> = _scene.asStateFlow()

    /** Calls going on without this phone, by the chat they're in: a group's we could join, or ours on another device. */
    private val _elsewhere = MutableStateFlow<Map<String, CallView>>(emptyMap())
    val elsewhere: StateFlow<Map<String, CallView>> = _elsewhere.asStateFlow()

    /** Things to tell the person once the call's own screen is gone. */
    private val _problems = MutableSharedFlow<String>(extraBufferCapacity = 4)
    val problems: SharedFlow<String> = _problems.asSharedFlow()

    /** The app's screens are syncing; without them, a call syncs for itself. */
    private val appSyncing = MutableStateFlow(false)
    private var prepared: Deferred<Unit>? = null
    private val refreshing = Mutex()
    private val telling = Mutex()

    private lateinit var app: Context
    private var session: CallMediaSession? = null
    private var ringer: Ringer? = null
    private var syncJob: Job? = null
    private var goodbyeJob: Job? = null
    private var visibilityJob: Job? = null
    private var nearEar: PowerManager.WakeLock? = null

    /** Another app took our camera while the call floated over it. We get it back in the app. */
    private var cameraTaken = false

    /** The call we hung up ourselves, rather than fell out of. */
    private var hungUp: String? = null

    /** The call whose ringing was put away, or ran out of time. */
    private var silenced: String? = null

    /**
     * Before any sync, when there's an account: once per process, tidies up
     * after a call the app was in when it stopped, and tells the chats that
     * we take calls.
     */
    suspend fun prepare(context: Context) = withContext(Dispatchers.Main.immediate) {
        app = context.applicationContext
        // Android takes the camera away from an app that's off screen, unless
        // its call floats over the others or shows on the lock screen. Going
        // from one to the other can be a moment of neither.
        if (visibilityJob == null) {
            visibilityJob = scope.launch {
                combine(AppVisibility.onScreen, AppVisibility.floating, AppVisibility.overLock) { onScreen, floating, overLock ->
                    onScreen to (onScreen || floating || overLock)
                }.distinctUntilChanged().collectLatest { (onScreen, inSight) ->
                    if (onScreen) cameraTaken = false
                    showRinging()
                    if (!inSight) delay(700)
                    followCamera()
                }
            }
        }
        val preparing = prepared ?: scope.async {
            runCatching {
                core {
                    it.endInterruptedCalls()
                    it.setCallsEnabled(true)
                }
            }.onFailure { Log.w(TAG, "couldn't get ready for calls", it) }
            refresh()
        }.also { prepared = it }
        preparing.join()
    }

    /** The account is about to leave this phone: hangs up first. */
    suspend fun leave() {
        val call = _ongoing.value?.call
        if (call != null && call.state in HERE) runCatching { core { it.endCall(call.id) } }
        forget()
    }

    /** The account is leaving this phone. */
    fun forget() {
        prepared?.cancel()
        prepared = null
        stop()
        _ongoing.value = null
        _elsewhere.value = emptyMap()
    }

    fun setAppSyncing(value: Boolean) {
        appSyncing.value = value
    }

    /** A sync said these calls changed. */
    fun changed(callIds: List<String>) {
        if (callIds.isNotEmpty()) scope.launch { catchUp(callIds) }
    }

    /** As [changed], but it rings, or has stopped, by the time this returns. */
    suspend fun catchUp(callIds: List<String>) {
        if (callIds.isEmpty()) return
        withContext(Dispatchers.Main.immediate) {
            refresh()
            // On its own: a call that's over ends the job that heard so.
            scope.launch { tellOfMissed(callIds) }
        }
    }

    fun hasMicrophone(context: Context): Boolean = allowed(context, Manifest.permission.RECORD_AUDIO)

    fun hasCamera(context: Context): Boolean = allowed(context, Manifest.permission.CAMERA)

    private fun allowed(context: Context, permission: String) =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    // ---- what people do ----

    /**
     * Calls the other person in a chat, or everyone in a group; if a call is
     * going on there, joins it. A video call without our [camera] is still
     * one. Throws what to tell the person if it can't.
     */
    suspend fun start(conversationId: String, video: Boolean, camera: Boolean) {
        prepared?.join()
        hungUp = null
        core { it.startCall(conversationId, video) }
        refresh()
        if (video && camera) setCamera(true)
    }

    /** Answers, or joins a group's call that's ringing; with [camera], ours goes on. */
    fun answer(callId: String, camera: Boolean) {
        hungUp = null
        scope.launch {
            act { it.answerCall(callId) }
            if (camera) setCamera(true)
        }
    }

    /** Hangs up, declines, leaves or gives up, whichever the call is at. */
    fun end() {
        val call = _ongoing.value?.call ?: return
        hungUp = call.id
        // Quiet at once; the rest follows.
        session?.setMuted(true)
        session?.setCamera(false)
        ringer?.stop()
        scope.launch { act { it.endCall(call.id) } }
    }

    /** Stops the ringing, not the call: it can still be answered in the app. False if nothing rang. */
    fun silence(): Boolean {
        val ringing = _ongoing.value?.call?.takeIf { it.state == CallState.RINGING && it.id != silenced } ?: return false
        silenced = ringing.id
        ringer?.stop()
        return true
    }

    /** On the call's page, a volume key quiets the ringing before it turns anything down, as on any phone that rings. */
    fun silenceWith(keyCode: Int): Boolean =
        (keyCode == KeyEvent.KEYCODE_VOLUME_DOWN || keyCode == KeyEvent.KEYCODE_VOLUME_UP) && silence()

    fun setMuted(value: Boolean) {
        session?.setMuted(value)
        _ongoing.update { it?.copy(muted = value) }
        tellTheOthers()
    }

    fun setSpeaker(value: Boolean) {
        session?.setSpeaker(value)
        _ongoing.update { it?.copy(speaker = value) }
        watchEar()
    }

    /** Turns a voice call into a video call and back, for our part of it. */
    fun setCamera(on: Boolean) {
        // It may have ended while someone answered it.
        if (_ongoing.value?.call?.state !in HERE) return
        _ongoing.update { it?.copy(camera = on, asksForCamera = false, notice = null) }
        followCamera()
    }

    fun flipCamera() {
        session?.flipCamera()
    }

    /** No, our camera stays off. */
    fun keepCameraOff() = _ongoing.update { it?.copy(asksForCamera = false) }

    fun setMinimized(value: Boolean) = _ongoing.update { it?.copy(minimized = value) }

    /** Something about the call that has to be said on it. */
    fun note(text: String?) = _ongoing.update { it?.copy(notice = text) }

    /** The code everyone in it can read out; null while there's none. */
    suspend fun check(): ChatCheck? {
        val id = _ongoing.value?.call?.id ?: return null
        return runCatching { core { it.callCheck(id) } }.getOrNull()
    }

    /** Gets a view ready for the call's pictures. */
    fun prepare(view: TextureViewRenderer) {
        session?.prepare(view)
    }

    private suspend fun act(work: (MessengerClient) -> Unit) {
        try {
            core(work)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "a call action failed", e)
        }
        refresh()
    }

    private suspend fun <T> core(work: (MessengerClient) -> T): T =
        withContext(Dispatchers.IO) { work(MessengerCore.openExisting(app)) }

    // ---- our camera ----

    private fun sendsCamera(now: OngoingCall) =
        now.camera && !cameraTaken && (AppVisibility.onScreen.value || AppVisibility.floating.value || AppVisibility.overLock.value)

    /** The camera as asked for, as long as the call can be seen, and all that hangs on it. */
    private fun followCamera() {
        val now = _ongoing.value ?: return
        session?.setCamera(sendsCamera(now))
        followVideo()
        tellTheOthers()
    }

    /** Where sound goes, and whether an ear may be at the screen. */
    private fun followVideo() {
        session?.setOutLoud(_ongoing.value?.hasVideo == true)
        watchEar()
    }

    /** Keeps the others told whether we're muted and our camera is on. */
    private fun tellTheOthers() {
        scope.launch {
            // One at a time, each with what's true by then: the last one stands.
            telling.withLock {
                val now = _ongoing.value ?: return@withLock
                if (now.call.state !in HERE || now.call.state == CallState.RINGING) return@withLock
                val camera = sendsCamera(now)
                try {
                    core { it.setCallSending(now.call.id, now.muted, camera) }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Log.i(TAG, "the others weren't told: ${e.message}")
                }
            }
            refresh()
        }
    }

    // ---- following the core ----

    private suspend fun refresh(): Unit = refreshing.withLock {
        val shown = _ongoing.value
        val call = try {
            val (calls, ours) = core { client ->
                val calls = client.calls()
                calls to (calls.firstOrNull { it.state in HERE } ?: shown?.let { client.call(it.call.id) })
            }
            _elsewhere.value = calls
                .filter { it.state == CallState.OPEN || it.state == CallState.ELSEWHERE }
                .associateBy { it.conversationId }
            ours
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "couldn't read the calls", e)
            return@withLock
        } ?: return@withLock
        if (call.state !in HERE) {
            if (shown != null && shown.call.state in HERE) sayGoodbye(shown, call)
            return@withLock
        }
        goodbyeJob?.cancel()
        val known = shown?.takeIf { it.call.id == call.id } ?: core { named(it, call) }
        _ongoing.update { (it?.takeIf { now -> now.call.id == call.id } ?: known).with(call) }
        follow(call)
    }

    /** A call that's new here, with what to call who's in it. */
    private fun named(client: MessengerClient, call: CallView): OngoingCall {
        val chat = client.conversations().firstOrNull { it.id == call.conversationId }
        val people = client.profiles().associateBy { it.username }
        return OngoingCall(
            call,
            name = chat?.let(people::nameOf) ?: people.nameOf(call.startedBy),
            username = if (call.isGroup) null else chat?.title ?: call.startedBy,
            startedBy = people.nameOf(call.startedBy),
            secret = chat?.locked == true,
        )
    }

    /** The same call, as it is now. */
    private fun OngoingCall.with(now: CallView): OngoingCall {
        // In a call between two that had no video: a camera going on asks for
        // ours as well. In a group, that would be a lot of asking.
        val theirsWentOn = !call.video && now.video && !now.isGroup && now.state == CallState.ACTIVE && !camera
        val theirsIsOn = now.media?.others.orEmpty().any { it.camera }
        return copy(call = now, asksForCamera = (asksForCamera || theirsWentOn) && theirsIsOn && !camera)
    }

    private fun follow(call: CallView) {
        val ringer = ringer ?: Ringer(app).also { ringer = it }
        when (call.state) {
            CallState.RINGING -> if (ringsAloud(call)) ringer.ring()
            CallState.CALLING -> ringer.ringOut()
            else -> ringer.stop()
        }
        if (call.state == CallState.RINGING) {
            showRinging()
        } else {
            // Not before it's answered: connecting shows the media server
            // our address.
            CallNotifications.cancelRinging(app)
            if (session == null) CallService.start(app)
            val session = session ?: CallMediaSession(app, _scene, SessionEvents(call.id)).also {
                session = it
                _ongoing.update { ongoing -> ongoing?.copy(canFlip = it.canFlip) }
            }
            call.media?.let(session::update)
            if (call.state == CallState.ACTIVE) session.startSending()
        }
        followVideo()
        if (syncJob?.isActive != true) syncJob = scope.launch { syncWithoutTheApp() }
    }

    /** On screen, the app shows the call itself. Off screen, a notification does, and that lights up a locked phone. */
    private fun showRinging() {
        val now = _ongoing.value?.takeIf { it.call.state == CallState.RINGING } ?: return
        if (AppVisibility.onScreen.value) CallNotifications.cancelRinging(app) else CallNotifications.showRinging(app, now, quiet = now.call.id == silenced)
    }

    /** Not in a muted chat, not once it's put away, and not with nothing to see of it. */
    private fun ringsAloud(call: CallView) =
        !call.silent && call.id != silenced && (AppVisibility.onScreen.value || Notifier.allowed(app))

    /** With the app off screen, a call nobody answered leaves a notification. */
    private suspend fun tellOfMissed(callIds: List<String>) {
        for (id in callIds) {
            if (AppVisibility.onScreen.value) return
            runCatching {
                val call = core { it.call(id) }
                if (call.endReason != CallEndReason.MISSED || call.silent) return@runCatching
                val missed = core { named(it, call) }
                CallNotifications.showMissed(app, call, missed.name.takeIf { !missed.secret })
            }.onFailure { Log.w(TAG, "couldn't tell of a missed call", it) }
        }
    }

    /** How it ended, for a moment; then it's gone. */
    private fun sayGoodbye(shown: OngoingCall, call: CallView) {
        stop()
        _ongoing.update { it?.copy(call = call, camera = false, asksForCamera = false, minimized = false) }
        val quiet = call.state != CallState.ENDED || call.endReason == CallEndReason.REPLACED
        if (call.state == CallState.OPEN && hungUp != call.id && shown.call.state != CallState.RINGING) {
            _problems.tryEmit(
                if (shown.call.state == CallState.JOINING) "Couldn't get into the call. Try again" else "You dropped out of the call. You can join again from the chat",
            )
        }
        goodbyeJob?.cancel()
        goodbyeJob = scope.launch {
            if (!quiet) delay(1_600)
            _ongoing.update { if (it?.call?.id == call.id) null else it }
        }
    }

    private fun stop() {
        session?.close()
        session = null
        cameraTaken = false
        ringer?.stop()
        syncJob?.cancel()
        syncJob = null
        watchEar()
        // The service stops itself once there's no call: stopped from here
        // before it's up, it would take the app down with it.
        if (::app.isInitialized) CallNotifications.cancelRinging(app)
    }

    /** Keys change during a call, so it needs syncs even when the app's screens are gone. */
    private suspend fun syncWithoutTheApp() {
        while (true) {
            appSyncing.first { !it }
            try {
                val report = core { it.sync(10_000u) }
                catchUp(report.callsChanged)
            } catch (e: MessengerException) {
                delay(2_000)
            }
        }
    }

    /** The screen goes dark at the ear, so a cheek can't press anything. Not with video, which is looked at. */
    @SuppressLint("WakelockTimeout") // let go when the call ends
    private fun watchEar() {
        val call = _ongoing.value
        val wanted = session != null && call != null && !call.speaker && !call.hasVideo
        if (wanted && nearEar == null) {
            val power = app.getSystemService(PowerManager::class.java)
            if (power.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK)) {
                nearEar = power.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "messenger:call").apply { acquire() }
            }
        } else if (!wanted) {
            nearEar?.release(PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY)
            nearEar = null
        }
    }

    private class SessionEvents(private val callId: String) : CallMediaSession.Events {
        override fun onConnected(connected: Boolean) = change { it.copy(connected = connected) }

        override fun onTrouble(trouble: Boolean) = change { it.copy(trouble = trouble) }

        override fun onPresence(identity: String, present: Boolean) {
            scope.launch { runCatching { core { it.setCallPersonPresent(callId, identity, present) } } }
        }

        override fun onRoomLost() {
            change { it.copy(connected = false) }
            scope.launch { act { it.callRoomLost(callId) } }
        }

        override fun onCannotSend() {
            _problems.tryEmit("Your sound couldn't be encrypted, so the call ended")
            end()
        }

        override fun onCameraFailed() {
            change { it.copy(camera = false, notice = "Your camera couldn't be used, so it's off") }
            followCamera()
        }

        override fun onCameraLost() {
            if (AppVisibility.onScreen.value || AppVisibility.overLock.value) return onCameraFailed()
            cameraTaken = true
            followCamera()
        }

        override fun onSpeaker(on: Boolean) {
            change { it.copy(speaker = on) }
            watchEar()
        }

        private fun change(with: (OngoingCall) -> OngoingCall) =
            _ongoing.update { if (it?.call?.id == callId) with(it) else it }
    }

    /** The call is at this phone. */
    private val HERE = setOf(CallState.CALLING, CallState.RINGING, CallState.JOINING, CallState.ACTIVE)
}
