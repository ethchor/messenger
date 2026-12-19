package com.qwantarc.messenger.calls

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.os.PowerManager
import android.util.Log
import androidx.core.content.ContextCompat
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.core.CallEndReason
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.CallView
import com.qwantarc.messenger.core.ChatCheck
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.MessengerException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** The call on this phone, as the screens show it. */
data class OngoingCall(
    val call: CallView,
    /** Who it's with. */
    val name: String,
    val connected: Boolean = false,
    val muted: Boolean = false,
    val speaker: Boolean = false,
    /** Their sound can't be decrypted. */
    val trouble: Boolean = false,
    /** Out of the way, as a bar over the app. */
    val minimized: Boolean = false,
)

/**
 * Calls on this phone, one at a time, for as long as the process lives: a
 * call goes on when the screens are gone. The core decides everything about
 * the call; this follows it with sound, ringing and a notification. Only 1:1
 * calls so far.
 */
object Calls {
    private const val TAG = "Calls"
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val _ongoing = MutableStateFlow<OngoingCall?>(null)
    val ongoing: StateFlow<OngoingCall?> = _ongoing.asStateFlow()

    /** The app's screens are syncing; without them, a call syncs for itself. */
    private val appSyncing = MutableStateFlow(false)
    private var prepared: Deferred<Unit>? = null
    private val refreshing = Mutex()

    private lateinit var app: Context
    private var session: CallMediaSession? = null
    private var ringer: Ringer? = null
    private var syncJob: Job? = null
    private var goodbyeJob: Job? = null
    private var nearEar: PowerManager.WakeLock? = null

    /**
     * Before any sync, when there's an account: once per process, tidies up
     * after a call the app was in when it stopped, and tells the chats that
     * we take calls.
     */
    suspend fun prepare(context: Context) = withContext(Dispatchers.Main.immediate) {
        app = context.applicationContext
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
    }

    fun setAppSyncing(value: Boolean) {
        appSyncing.value = value
    }

    /** A sync said these calls changed. */
    fun changed(callIds: List<String>) {
        if (callIds.isNotEmpty()) scope.launch { refresh() }
    }

    fun hasMicrophone(context: Context): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    // ---- what people do ----

    /** Calls the other person in a chat. Throws what to tell the person if it can't. */
    suspend fun start(conversationId: String) {
        prepared?.join()
        core { it.startCall(conversationId, false) }
        refresh()
    }

    fun answer(callId: String) = act { it.answerCall(callId) }

    /** Hangs up, declines, or gives up, whichever the call is at. */
    fun end() {
        val call = _ongoing.value?.call ?: return
        // Quiet at once; the rest follows.
        session?.setMuted(true)
        ringer?.stop()
        act { it.endCall(call.id) }
    }

    fun setMuted(value: Boolean) {
        session?.setMuted(value)
        _ongoing.update { it?.copy(muted = value) }
    }

    fun setSpeaker(value: Boolean) {
        session?.setSpeaker(value)
        _ongoing.update { it?.copy(speaker = value) }
        watchEar()
    }

    fun setMinimized(value: Boolean) = _ongoing.update { it?.copy(minimized = value) }

    /** The code both can read out; null while there's none. */
    suspend fun check(): ChatCheck? {
        val id = _ongoing.value?.call?.id ?: return null
        return runCatching { core { it.callCheck(id) } }.getOrNull()
    }

    private fun act(work: (MessengerClient) -> Unit) {
        scope.launch {
            try {
                core(work)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w(TAG, "a call action failed", e)
            }
            refresh()
        }
    }

    private suspend fun <T> core(work: (MessengerClient) -> T): T =
        withContext(Dispatchers.IO) { work(MessengerCore.openExisting(app)) }

    // ---- following the core ----

    private suspend fun refresh(): Unit = refreshing.withLock {
        val shown = _ongoing.value
        val call = try {
            core { client ->
                client.calls().firstOrNull { !it.isGroup && it.state in HERE }
                    ?: shown?.let { client.call(it.call.id) }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "couldn't read the call", e)
            return@withLock
        } ?: return@withLock
        if (call.state !in HERE) {
            if (shown != null && shown.call.state in HERE) sayGoodbye(call)
            return@withLock
        }
        goodbyeJob?.cancel()
        val name = shown?.takeIf { it.call.id == call.id }?.name
            ?: core { it.conversations() }.firstOrNull { it.id == call.conversationId }?.title
            ?: call.startedBy
        _ongoing.update { if (it?.call?.id == call.id) it.copy(call = call) else OngoingCall(call, name) }
        follow(call)
    }

    private fun follow(call: CallView) {
        val ringer = ringer ?: Ringer(app).also { ringer = it }
        when (call.state) {
            CallState.RINGING -> if (!call.silent) ringer.ring()
            CallState.CALLING -> ringer.ringOut()
            else -> ringer.stop()
        }
        if (call.state == CallState.RINGING) {
            CallNotifications.showRinging(app, _ongoing.value ?: return)
        } else {
            // Not before it's answered: connecting shows the media server
            // our address.
            CallNotifications.cancelRinging(app)
            if (session == null) CallService.start(app)
            val session = session ?: CallMediaSession(app, SessionEvents(call.id)).also { session = it }
            call.media?.let(session::update)
            if (call.state == CallState.ACTIVE) session.startSending()
        }
        watchEar()
        if (syncJob?.isActive != true) syncJob = scope.launch { syncWithoutTheApp() }
    }

    /** How it ended, for a moment; then it's gone. */
    private fun sayGoodbye(call: CallView) {
        stop()
        _ongoing.update { it?.copy(call = call, minimized = false) }
        val quiet = call.state != CallState.ENDED || call.endReason == CallEndReason.REPLACED
        goodbyeJob?.cancel()
        goodbyeJob = scope.launch {
            if (!quiet) delay(1_600)
            _ongoing.update { if (it?.call?.id == call.id) null else it }
        }
    }

    private fun stop() {
        session?.close()
        session = null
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
                if (report.callsChanged.isNotEmpty()) refresh()
            } catch (e: MessengerException) {
                delay(2_000)
            }
        }
    }

    /** The screen goes dark at the ear, so a cheek can't press anything. */
    @SuppressLint("WakelockTimeout") // let go when the call ends
    private fun watchEar() {
        val call = _ongoing.value
        val wanted = session != null && call != null && !call.speaker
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
            act { it.callRoomLost(callId) }
        }

        override fun onCannotSend() = end()

        private fun change(with: (OngoingCall) -> OngoingCall) =
            _ongoing.update { if (it?.call?.id == callId) with(it) else it }
    }

    /** The call is at this phone. */
    private val HERE = setOf(CallState.CALLING, CallState.RINGING, CallState.ACTIVE)
}
