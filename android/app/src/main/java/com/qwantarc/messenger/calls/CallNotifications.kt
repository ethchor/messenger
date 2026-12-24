package com.qwantarc.messenger.calls

import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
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

    /** Someone tapped the notification; without it, Android opened the page to ring. */
    const val EXTRA_TAPPED = "com.qwantarc.messenger.TAPPED"
    const val ONGOING_ID = 9
    private const val RINGING_ID = 10
    private const val GROUP_RINGING = "ringing"
    private const val CHANNEL_RINGING = "calls-ringing"
    private const val CHANNEL_ONGOING = "calls-ongoing"
    private const val CHANNEL_MISSED = "calls-missed"
    private const val TAG_MISSED = "missed-call"

    /** Just longer than the core lets a call ring. */
    private const val RINGS_FOR_MS = 52_000L

    /** The call that's told of, once: shown again, it would light up the phone again. */
    private var ringing: String? = null

    /**
     * Whether a call may light up a locked phone. From Android 14 on, that can
     * be taken away, and Google Play gives it only to apps for calls.
     */
    fun mayShowOverLock(context: Context): Boolean = NotificationManagerCompat.from(context).canUseFullScreenIntent()

    /** Android's page where that is allowed again. */
    @SuppressLint("InlinedApi") // before Android 14 it can't be taken away
    fun overLockSettings(context: Context): Intent =
        Intent(Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, Uri.fromParts("package", context.packageName, null))

    /** Whether to say who's calling: not in a locked chat, nor with names left out of notifications. */
    private fun named(context: Context, ongoing: OngoingCall) = !ongoing.secret && Push.showsPreviews(context)

    /**
     * Someone's calling while the app isn't on screen. On a phone in use, it's
     * Android's own notice for calls, with its buttons; a locked phone lights
     * up with the call's page ([CallActivity]). [quiet]: its ringing was put
     * away, so it doesn't light up anything.
     */
    @SuppressLint("MissingPermission") // checked in Notifier.allowed()
    fun showRinging(context: Context, ongoing: OngoingCall, quiet: Boolean) {
        val call = ongoing.call
        if (call.silent || ringing == call.id || !Notifier.allowed(context)) return
        ringing = call.id
        val manager = NotificationManagerCompat.from(context)
        // Silent itself: the phone's ringtone plays meanwhile (Ringer).
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_RINGING, "Incoming calls", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "When someone calls you"
                setSound(null, null)
            },
        )
        val named = named(context, ongoing)
        val builder = NotificationCompat.Builder(context, CHANNEL_RINGING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(if (named) ongoing.name else "Qchat")
            .setContentText(incoming(ongoing, named))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setOngoing(true)
            // On its own: Android folds those without a group into one, and
            // the call would be a line in it, without its buttons.
            .setGroup(GROUP_RINGING)
            .setTimeoutAfter(RINGS_FOR_MS)
            // Android sends this when the time is up or it's swiped away, also
            // while the app itself is frozen and would ring on.
            .setDeleteIntent(CallService.silenceIntent(context))
            .setContentIntent(open(context, 2))
        val decline = CallService.hangUpIntent(context)
        val answer = open(context, 3, call)
        // Android writes the app's name next to it.
        val caller = Person.Builder().setName(if (named) ongoing.name else "Someone").setImportant(true).build()
        val asCall = !quiet && runCatching {
            builder.setStyle(NotificationCompat.CallStyle.forIncomingCall(caller, decline, answer).setIsVideo(call.video))
                .setFullScreenIntent(page(context), true)
            manager.notify(RINGING_ID, builder.build())
        }.onFailure { Log.w("CallNotifications", "Android won't show it as a call", it) }.isSuccess
        if (!asCall) {
            builder.setStyle(null).setFullScreenIntent(null, false)
                .addAction(0, "Decline", decline).addAction(0, if (call.isGroup) "Join" else "Answer", answer)
            manager.notify(RINGING_ID, builder.build())
        }
        // They're calling again.
        cancelMissed(context, call.conversationId)
    }

    /** What's calling: in a group also who, if that may be said. */
    private fun incoming(ongoing: OngoingCall, named: Boolean): String {
        val what = if (ongoing.call.video) "video call" else "call"
        return if (ongoing.call.isGroup && named) "${ongoing.startedBy} started a $what" else "Incoming $what"
    }

    fun cancelRinging(context: Context) {
        ringing = null
        NotificationManagerCompat.from(context).cancel(RINGING_ID)
    }

    /** Nobody answered; without a [name], it doesn't say whose call. It opens the chat. */
    @SuppressLint("MissingPermission") // checked in Notifier.allowed()
    fun showMissed(context: Context, call: CallView, name: String?) {
        if (!Notifier.allowed(context)) return
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_MISSED, "Missed calls", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "When someone called and you didn't answer"
            },
        )
        val builder = NotificationCompat.Builder(context, CHANNEL_MISSED)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(name?.takeIf { Push.showsPreviews(context) } ?: "Qchat")
            .setContentText(if (call.video) "Missed video call" else "Missed call")
            .setCategory(NotificationCompat.CATEGORY_MISSED_CALL)
            .setAutoCancel(true)
            .setWhen(call.startedAtMs)
            .setShowWhen(true)
            .setContentIntent(Notifier.openIntent(context, call.conversationId, null))
        manager.notify(TAG_MISSED, call.conversationId.hashCode(), builder.build())
    }

    /** The missed call was seen in the chat, or there's a new one from it. */
    fun cancelMissed(context: Context, conversationId: String) =
        NotificationManagerCompat.from(context).cancel(TAG_MISSED, conversationId.hashCode())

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
            .setContentTitle(if (ongoing != null && named(context, ongoing)) ongoing.name else "Qchat")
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

    /** To the call, or with [answer] into it: in the app, or while the phone is locked, over its lock screen. */
    private fun open(context: Context, request: Int, answer: CallView? = null): PendingIntent {
        val locked = context.getSystemService(KeyguardManager::class.java).isKeyguardLocked
        val intent = Intent(context, if (locked) CallActivity::class.java else MainActivity::class.java)
            .addFlags(if (locked) Intent.FLAG_ACTIVITY_NEW_TASK else Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            .putExtra(EXTRA_TAPPED, true)
        if (answer != null) intent.putExtra(EXTRA_ANSWER, answer.id).putExtra(EXTRA_VIDEO, answer.video)
        return PendingIntent.getActivity(context, request, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    /** The call's page, which Android opens by itself on a phone that's locked or dark. */
    private fun page(context: Context): PendingIntent = PendingIntent.getActivity(
        context, 6, Intent(context, CallActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE,
    )
}
