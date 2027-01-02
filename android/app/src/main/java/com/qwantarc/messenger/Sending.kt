package com.qwantarc.messenger

import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.MessengerException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Sends what was just done here, and word of what came. The core keeps it all
 * and comes back at once, so the screen shows it already. Offline, this tries
 * again for a while, and after that once a sync gets through.
 */
object Sending {
    private const val TRIES = 5
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var round: Job? = null
    private var pause: Job? = null
    private var again = false

    /** Something went: messages that were on their way have arrived. */
    private val _sent = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val sent: SharedFlow<Unit> = _sent.asSharedFlow()

    /** Something may still be waiting to go. */
    val isBusy: Boolean get() = round?.isActive == true

    fun now() {
        scope.launch {
            again = true
            pause?.cancel()
            if (round?.isActive != true) round = scope.launch { send() }
        }
    }

    /** The same for work that Android may stop right after: all has gone once this returns. It blocks, and throws offline. */
    fun all(client: MessengerClient) {
        while (client.sendQueued()) _sent.tryEmit(Unit)
    }

    /** On another network: what's still open over the last one would only time out. */
    fun startOver() {
        scope.launch {
            round?.cancel()
            round = null
            now()
        }
    }

    private suspend fun send() {
        var failures = 0
        while (again) {
            again = false
            try {
                val client = MessengerCore.client ?: return
                withContext(Dispatchers.IO) { all(client) }
                failures = 0
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Anything else, the sync runs into as well, and says so.
                if (e !is MessengerException.Network || ++failures == TRIES) continue
                // Something new to send ends the wait.
                pause = scope.launch { delay(500L shl failures) }.also { it.join() }
                again = true
            }
        }
    }
}
