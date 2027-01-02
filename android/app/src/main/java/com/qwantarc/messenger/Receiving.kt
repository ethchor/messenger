package com.qwantarc.messenger

import android.content.Context
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.SyncReport
import com.qwantarc.messenger.push.PushSyncWorker

/**
 * Takes in what came, for work other than a push's. Only one sync hears that
 * someone calls, whatever it was for, so that one has to let it ring.
 */
object Receiving {
    /**
     * Whoever calls rings by the time this returns. A sync that tells of a
     * call leaves the rest for the next: what else came, what's due, and word
     * of the files. So this says what the last one said, or null if that left
     * something too. Throws offline.
     */
    suspend fun all(context: Context, client: MessengerClient): SyncReport? {
        Calls.prepare(context)
        var rings = false
        repeat(5) {
            val report = client.sync(0u)
            if (report.callsChanged.isEmpty()) return report
            Calls.catchUp(report.callsChanged)
            if (!rings && Calls.ongoing.value?.call?.state == CallState.RINGING) {
                rings = true
                // It lasts for as long as it rings. This work can't: Android
                // may have started it again in a way that doesn't keep the
                // app from being frozen, with the ringtone going on.
                PushSyncWorker.enqueue(context)
            }
        }
        return null
    }
}
