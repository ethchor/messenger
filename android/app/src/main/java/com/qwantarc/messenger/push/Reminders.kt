package com.qwantarc.messenger.push

import android.annotation.SuppressLint
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.qwantarc.messenger.MainActivity
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.R
import com.qwantarc.messenger.Receiving
import com.qwantarc.messenger.Sending
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.MessengerException
import com.qwantarc.messenger.core.Reminder
import com.qwantarc.messenger.core.ReminderKind
import com.qwantarc.messenger.ui.whoAndWhere
import java.time.ZonedDateTime
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * What this phone does at a time of its own: it sends messages that waited
 * for it, and says so when one couldn't go. The core knows what's due and
 * when to ask it again; an alarm wakes the app for that.
 */
object Reminders {
    /** With [Notifier.EXTRA_CONVERSATION]: show the messages that wait there. */
    const val EXTRA_WAITING = "com.qwantarc.messenger.WAITING"

    /** With [Notifier.EXTRA_CONVERSATION]: the message to open it at. */
    const val EXTRA_MESSAGE = "com.qwantarc.messenger.MESSAGE"

    /** With [EXTRA_MESSAGE], on a reminder's button: when it's to come again. Without it, it's done with. */
    private const val EXTRA_AGAIN = "com.qwantarc.messenger.AGAIN"
    private const val CHANNEL = "reminders"
    private const val TAG = "reminder"
    private const val EXTRA_ID = "com.qwantarc.messenger.REMINDER"

    /** One round at a time: two would show the same ones. */
    private val round = Mutex()

    /** Goes through what's due. Call it after a sync, and after changing what waits. */
    suspend fun refresh(context: Context, client: MessengerClient) = withContext(Dispatchers.IO) {
        round.withLock {
            val manager = NotificationManagerCompat.from(context)
            val shown = runCatching { manager.activeNotifications }.getOrDefault(emptyList())
                .filter { it.tag == TAG }.associate { it.notification.extras.getString(EXTRA_ID).orEmpty() to it.id }
            // Where nothing can be shown the core isn't to think it was.
            val most = if (Notifier.allowed(context)) 20u else 0u
            val changes = runCatching { client.remindersToShow(shown.keys.toList(), wakesUp = true, limit = most) }.getOrNull() ?: return@withLock
            changes.withdraw.forEach { id -> shown[id]?.let { manager.cancel(TAG, it) } }
            changes.show.forEach { show(context, it) }
            wakeAt(context, changes.nextAtMs)
        }
    }

    // ---- waking up ----

    /** Whether Android wakes the app on time. Otherwise it may be up to an hour late. */
    fun isExact(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.S || context.getSystemService(AlarmManager::class.java).canScheduleExactAlarms()

    /** Android's page where the app is allowed exact times. */
    fun askForExact(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        val page = Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, Uri.fromParts("package", context.packageName, null))
        runCatching { context.startActivity(page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    private fun alarm(context: Context): PendingIntent = PendingIntent.getBroadcast(
        context, 0, Intent(context, WakeUpReceiver::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    @SuppressLint("MissingPermission") // asked for in isExact()
    private fun wakeAt(context: Context, ms: Long?) {
        val alarms = context.getSystemService(AlarmManager::class.java)
        val alarm = alarm(context)
        if (ms == null) return alarms.cancel(alarm)
        try {
            if (isExact(context)) return alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, ms, alarm)
        } catch (e: SecurityException) {
            // Taken back just now.
        }
        alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, ms, alarm)
    }

    /** The account is leaving this phone. */
    fun forget(context: Context) {
        context.getSystemService(AlarmManager::class.java).cancel(alarm(context))
        WorkManager.getInstance(context).cancelUniqueWork(WakeUpWorker.NAME)
        WorkManager.getInstance(context).cancelUniqueWork(WakeUpWorker.ONLINE)
        WorkManager.getInstance(context).cancelUniqueWork(WakeUpWorker.DONE)
    }

    // ---- notifications ----

    @SuppressLint("MissingPermission") // refresh() asks for none where they aren't allowed
    private fun show(context: Context, reminder: Reminder) {
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Reminders", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "What you asked to be reminded of, and messages that couldn't go out at their time"
            },
        )
        // Nothing about who or what, for a locked chat or with that switched off.
        val hidden = reminder.locked || !Push.showsPreviews(context)
        val plain = builder(context, reminder).setContentTitle("Qchat").setContentText(plainWords(reminder)).build()
        val builder = builder(context, reminder).setVisibility(NotificationCompat.VISIBILITY_PRIVATE).setPublicVersion(plain)
        if (hidden) {
            builder.setContentTitle("Qchat").setContentText(plainWords(reminder))
        } else {
            val words = words(reminder)
            builder.setContentTitle(title(reminder)).setContentText(words).setStyle(NotificationCompat.BigTextStyle().bigText(words))
        }
        manager.notify(TAG, reminder.id.hashCode(), builder.build())
    }

    private fun plainWords(reminder: Reminder) = when (reminder.kind) {
        ReminderKind.SAVED -> "Reminder"
        ReminderKind.READY_TO_SEND -> "A message is ready to send"
        ReminderKind.NOT_SENT -> "A message didn't go out"
    }

    private fun title(reminder: Reminder) = when (reminder.kind) {
        ReminderKind.SAVED -> "Reminder"
        ReminderKind.READY_TO_SEND -> "Your message to ${reminder.title} is ready to send"
        ReminderKind.NOT_SENT -> "Your message to ${reminder.title} didn't go out"
    }

    private fun words(reminder: Reminder): String {
        if (reminder.kind != ReminderKind.SAVED) return reminder.text
        // It has no name for one of ours but "You".
        val from = whoAndWhere(reminder.senderName, ours = reminder.senderName == "You", reminder.title, reminder.isGroup)
        return "$from: ${reminder.text}"
    }

    private fun builder(context: Context, reminder: Reminder): NotificationCompat.Builder {
        val builder = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setCategory(NotificationCompat.CATEGORY_REMINDER)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setWhen(reminder.atMs)
            .setShowWhen(true)
            .addExtras(Bundle().apply { putString(EXTRA_ID, reminder.id) })
            .setContentIntent(open(context, reminder))
        if (reminder.kind == ReminderKind.SAVED) {
            builder.addAction(0, "Done", answer(context, reminder, null))
            // Android has less room for these than the iPhone.
            Again.entries.forEach { builder.addAction(0, it.title, answer(context, reminder, it)) }
        }
        return builder
    }

    /** When to be reminded again. */
    private enum class Again(val title: String) {
        IN_AN_HOUR("In an hour"),
        TOMORROW("Tomorrow");

        /** Tomorrow is at nine in the morning. */
        fun at(now: ZonedDateTime = ZonedDateTime.now()): Long = when (this) {
            IN_AN_HOUR -> now.plusHours(1)
            TOMORROW -> now.toLocalDate().plusDays(1).atTime(9, 0).atZone(now.zone)
        }.toInstant().toEpochMilli()
    }

    /** One of its buttons: to be reminded [again], or null for done. */
    private fun answer(context: Context, reminder: Reminder, again: Again?): PendingIntent {
        val intent = Intent(context, ReminderDoneReceiver::class.java)
            // Its own, next to those of other reminders and its other buttons.
            .setData(Uri.fromParts("reminder", reminder.id, again?.name))
            .putExtra(EXTRA_ID, reminder.id)
            .putExtra(EXTRA_MESSAGE, reminder.messageId)
            .putExtra(Notifier.EXTRA_CONVERSATION, reminder.conversationId)
            .putExtra(EXTRA_AGAIN, again?.name)
        return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    internal fun onAnswer(context: Context, intent: Intent) {
        val message = intent.getStringExtra(EXTRA_MESSAGE) ?: return
        val again = intent.getStringExtra(EXTRA_AGAIN)?.let { name -> Again.entries.firstOrNull { it.name == name } }
        NotificationManagerCompat.from(context).cancel(TAG, intent.getStringExtra(EXTRA_ID).hashCode())
        WakeUpWorker.enqueueAnswer(context, intent.getStringExtra(Notifier.EXTRA_CONVERSATION).orEmpty(), message, again?.at())
    }

    /** Opens the chat, at what it's about. */
    private fun open(context: Context, reminder: Reminder): PendingIntent = activity(context, reminder, "open") {
        if (reminder.kind != ReminderKind.SAVED) return@activity putExtra(EXTRA_WAITING, true)
        reminder.threadRoot?.let { putExtra(Notifier.EXTRA_THREAD, it) }
        putExtra(EXTRA_MESSAGE, reminder.messageId)
    }

    private fun activity(context: Context, reminder: Reminder, what: String, extras: Intent.() -> Intent): PendingIntent {
        val intent = Intent(context, MainActivity::class.java)
            // Its own, next to those of other notifications.
            .setData(Uri.fromParts("reminder", reminder.id, what))
            .putExtra(Notifier.EXTRA_CONVERSATION, reminder.conversationId)
            .extras()
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    /** What Android 11 and older show while [WakeUpWorker] runs. */
    internal fun workingNotification(context: Context): Notification = Notifier.checkingNotification(context)
}

/** The time has come; or the phone started again or the app was updated, which drops its alarms. */
class WakeUpReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = WakeUpWorker.enqueue(context, online = false)
}

/** A button on a reminder: done, or again later. */
class ReminderDoneReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = Reminders.onAnswer(context, intent)
}

/** Sends the messages whose time has come, shows what's due, and sets the next alarm. */
class WakeUpWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        val client = runCatching { MessengerCore.openExisting(applicationContext) }.getOrNull()
            ?: return@withContext Result.success()
        if (runCatching { client.account() }.getOrNull() == null) return@withContext Result.success()
        // Kept even offline: the other devices hear of it when they can.
        inputData.getString(DONE)?.let { runCatching { client.answered(it) } }
        // A sync sends what's due, once it knows that no other device has.
        val cutShort = try {
            val report = Receiving.all(applicationContext, client)
            Sending.all(client)
            report == null
        } catch (e: CancellationException) {
            throw e
        } catch (e: MessengerException.Network) {
            true
        } catch (e: Exception) {
            false
        }
        Reminders.refresh(applicationContext, client)
        // A reminder needs no network. A message does, and goes once there is one.
        val waits = cutShort && runCatching { client.laterIsDue() }.getOrDefault(false)
        if (waits && ONLINE in tags) return@withContext Result.retry()
        if (waits) enqueue(applicationContext, online = true)
        Result.success()
    }

    /** Done with a reminder's message, or another time for it. */
    private fun MessengerClient.answered(message: String) {
        val chat = inputData.getString(CHAT).orEmpty()
        val at = inputData.getLong(AGAIN_AT, 0)
        if (at == 0L) return unsaveMessage(message)
        // It may have been taken off the list on another device just now.
        if (savedMessages(chat).any { it.message.id == message }) saveMessage(chat, message, at)
    }

    /** Whether one should have gone by now. One in a locked chat isn't in the list, but its chat says how many wait. */
    private fun MessengerClient.laterIsDue(): Boolean {
        val now = System.currentTimeMillis()
        return conversations().any { chat ->
            chat.later > 0u && laterMessages(chat.id).any { it.problem == null && it.sendAtMs <= now }
        }
    }

    // Before Android 12, urgent work runs as a foreground service and needs a notification.
    override suspend fun getForegroundInfo(): ForegroundInfo =
        ForegroundInfo(Notifier.CHECKING_ID, Reminders.workingNotification(applicationContext))

    companion object {
        const val NAME = "wake-up"

        /** The one that waits for a network. An alarm meanwhile has its own. */
        const val ONLINE = "wake-up-online"

        /** One was answered. Its input says which message under the same name, in which chat, and when it's to come again. */
        const val DONE = "reminder-done"
        private const val CHAT = "chat"
        private const val AGAIN_AT = "again-at"

        /** [againAt]: null if it's done with. */
        fun enqueueAnswer(context: Context, conversationId: String, messageId: String, againAt: Long?) {
            val request = OneTimeWorkRequestBuilder<WakeUpWorker>()
                .setInputData(workDataOf(DONE to messageId, CHAT to conversationId, AGAIN_AT to (againAt ?: 0L)))
                .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                .build()
            // After one that was done with just before, not instead.
            WorkManager.getInstance(context).enqueueUniqueWork(DONE, ExistingWorkPolicy.APPEND_OR_REPLACE, request)
        }

        fun enqueue(context: Context, online: Boolean) {
            val request = OneTimeWorkRequestBuilder<WakeUpWorker>().apply {
                if (online) {
                    setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                    // Android may think there's a network that leads nowhere.
                    setInitialDelay(30, TimeUnit.SECONDS)
                    setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                    addTag(ONLINE)
                } else {
                    setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
                }
            }.build()
            WorkManager.getInstance(context).enqueueUniqueWork(if (online) ONLINE else NAME, ExistingWorkPolicy.REPLACE, request)
        }
    }
}
