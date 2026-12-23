package com.qwantarc.messenger.calls

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.qwantarc.messenger.AppVisibility
import com.qwantarc.messenger.MainActivity
import com.qwantarc.messenger.R
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.CallView
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Push

/** The notifications of a call: someone's calling, and one going on. */
internal object CallNotifications {
    const val EXTRA_ANSWER = "com.qwantarc.messenger.ANSWER_CALL"
    const val EXTRA_VIDEO = "com.qwantarc.messenger.ANSWER_WITH_VIDEO"
    const val ONGOING_ID = 9
    private const val RINGING_ID = 10
    private const val CHANNEL_RINGING = "calls-ringing"
    private const val CHANNEL_ONGOING = "calls-ongoing"

    /** Just longer than the core lets a call ring. */
    private const val RINGS_FOR_MS = 52_000L

    /** Someone's calling while the app isn't on screen; on screen, the call itself shows. */
    @SuppressLint("MissingPermission") // checked in Notifier.allowed()
    fun showRinging(context: Context, ongoing: OngoingCall) {
        if (AppVisibility.onScreen.value || ongoing.call.silent || !Notifier.allowed(context)) return
        val manager = NotificationManagerCompat.from(context)
        // Silent itself: the phone's ringtone plays meanwhile (Ringer).
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_RINGING, "Incoming calls", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "When someone calls you"
                setSound(null, null)
            },
        )
        val builder = NotificationCompat.Builder(context, CHANNEL_RINGING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(if (Push.showsPreviews(context)) ongoing.name else "Messenger")
            .setContentText(incoming(context, ongoing.call))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setOngoing(true)
            .setTimeoutAfter(RINGS_FOR_MS)
            .setContentIntent(open(context, 2))
            .addAction(0, "Decline", CallService.hangUpIntent(context))
            .addAction(0, if (ongoing.call.isGroup) "Join" else "Answer", open(context, 3, ongoing.call))
        manager.notify(RINGING_ID, builder.build())
    }

    /** What's calling: in a group also who, unless previews are off. */
    private fun incoming(context: Context, call: CallView): String {
        val what = if (call.video) "video call" else "call"
        return if (call.isGroup && Push.showsPreviews(context)) "${call.startedBy} started a $what" else "Incoming $what"
    }

    fun cancelRinging(context: Context) = NotificationManagerCompat.from(context).cancel(RINGING_ID)

    /** For as long as a call goes on; Android needs it for the microphone. */
    fun ongoing(context: Context, ongoing: OngoingCall?): Notification {
        NotificationManagerCompat.from(context).createNotificationChannel(
            NotificationChannel(CHANNEL_ONGOING, "Calls", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown during a call"
                setShowBadge(false)
            },
        )
        val active = ongoing?.call?.state == CallState.ACTIVE
        val builder = NotificationCompat.Builder(context, CHANNEL_ONGOING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(if (ongoing != null && Push.showsPreviews(context)) ongoing.name else "Messenger")
            .setContentText(
                when {
                    !active -> if (ongoing?.call?.state == CallState.JOINING) "Joining…" else "Calling…"
                    ongoing?.call?.video == true -> "On a video call"
                    else -> "On a call"
                },
            )
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setContentIntent(open(context, 2))
            .addAction(0, if (ongoing?.call?.isGroup == true) "Leave" else "Hang up", CallService.hangUpIntent(context))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        val since = ongoing?.call?.answeredAtMs
        if (active && since != null) builder.setWhen(since).setUsesChronometer(true)
        return builder.build()
    }

    private fun open(context: Context, request: Int, answer: CallView? = null): PendingIntent {
        val intent = Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        if (answer != null) intent.putExtra(EXTRA_ANSWER, answer.id).putExtra(EXTRA_VIDEO, answer.video)
        return PendingIntent.getActivity(context, request, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
}
