package com.qwantarc.messenger.push

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.qwantarc.messenger.AppVisibility
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.Sending
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.MessengerClient
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Runs when a push arrives: fetches, decrypts and shows notifications. A
 * job rather than work in the push callback, so Android lets it finish.
 *
 * It lasts for as long as a call rings. Android freezes an app that has
 * nothing to do, its ringtone goes on without it, and nobody would hear that
 * the caller has given up.
 */
class PushSyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        val client = runCatching { MessengerCore.openExisting(applicationContext) }.getOrNull()
            ?: return@withContext Result.success()
        if (runCatching { client.account() }.getOrNull() == null) return@withContext Result.success()
        Calls.prepare(applicationContext)
        var seen = pushes.value
        fetch(client)
        withTimeoutOrNull(RINGS_FOR_MS) {
            while (true) {
                val now = combine(Calls.ongoing, pushes) { ongoing, count -> count.takeIf { ongoing?.call?.state == CallState.RINGING } }
                    .first { it != seen } ?: break
                // A push meanwhile, which may well be a message.
                seen = now
                fetch(client)
            }
        }
        // Whoever called hears that it was declined, before Android stops us.
        runCatching { Sending.all(client) }
        Result.success()
    }

    private suspend fun fetch(client: MessengerClient) {
        // It rings as soon as a sync says so. The next one gets ready for the
        // answer, and has the rest of what came.
        for (round in 0..2) {
            val calls = runCatching { client.sync(0u) }.getOrNull()?.callsChanged.orEmpty()
            Calls.catchUp(calls)
            if (calls.isEmpty()) break
        }
        show(client)
        // Word that it came.
        Sending.now()
    }

    private suspend fun show(client: MessengerClient) {
        // On screen, the app shows what's new itself.
        if (AppVisibility.onScreen.value) return
        val notes = runCatching { client.takeNotifications(50u) }.getOrDefault(emptyList())
        Notifier.show(applicationContext, notes)
        runCatching { Notifier.clearRead(applicationContext) { client.stillUnread(it) } }
        // Another device may have done with a reminder, or sent what waited.
        Reminders.refresh(applicationContext, client)
    }

    // Before Android 12, urgent work runs as a foreground service and needs a notification.
    override suspend fun getForegroundInfo(): ForegroundInfo =
        ForegroundInfo(Notifier.CHECKING_ID, Notifier.checkingNotification(applicationContext))

    companion object {
        /** Longer than the core lets a call ring. */
        private const val RINGS_FOR_MS = 60_000L

        /** How many pushes came since the app started. */
        private val pushes = MutableStateFlow(0)

        fun enqueue(context: Context) {
            pushes.update { it + 1 }
            val request = OneTimeWorkRequestBuilder<PushSyncWorker>()
                .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .build()
            // A push during a sync gets a sync of its own afterwards, if not before.
            WorkManager.getInstance(context).enqueueUniqueWork("push-sync", ExistingWorkPolicy.APPEND_OR_REPLACE, request)
        }
    }
}
