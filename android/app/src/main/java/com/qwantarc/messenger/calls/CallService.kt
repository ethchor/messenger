package com.qwantarc.messenger.calls

import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.qwantarc.messenger.push.Notifier
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.launch

/**
 * Keeps a call going with the app in the background: Android lets only a
 * service with a notification use the microphone there. [Calls] runs the
 * call itself.
 */
class CallService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var watching = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_HANG_UP || intent?.action == ACTION_SILENCE) {
            if (intent.action == ACTION_HANG_UP) Calls.end() else Calls.silence()
            if (!watching) stopSelf()
            return START_NOT_STICKY
        }
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        try {
            ServiceCompat.startForeground(this, CallNotifications.ONGOING_ID, CallNotifications.ongoing(this, Calls.ongoing.value), type)
        } catch (e: Exception) {
            // The call goes on while the app is open.
            Log.w("CallService", "can't run in the foreground", e)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!watching) {
            watching = true
            scope.launch {
                Calls.ongoing.distinctUntilChangedBy { it?.call?.run { state to video } }.collect { call ->
                    if (call == null) {
                        stopSelf()
                    } else if (Notifier.allowed(this@CallService)) {
                        @Suppress("MissingPermission") // checked in allowed()
                        NotificationManagerCompat.from(this@CallService)
                            .notify(CallNotifications.ONGOING_ID, CallNotifications.ongoing(this@CallService, call))
                    }
                }
            }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val ACTION_HANG_UP = "com.qwantarc.messenger.HANG_UP"
        private const val ACTION_SILENCE = "com.qwantarc.messenger.SILENCE"

        /** Only works while the app is on screen, which it is when someone calls or answers. */
        fun start(context: Context) {
            runCatching { ContextCompat.startForegroundService(context, Intent(context, CallService::class.java)) }
                .onFailure { Log.w("CallService", "can't start", it) }
        }

        fun hangUpIntent(context: Context): PendingIntent = intent(context, 4, ACTION_HANG_UP)

        /** Stops a call's ringing, not the call. */
        fun silenceIntent(context: Context): PendingIntent = intent(context, 5, ACTION_SILENCE)

        private fun intent(context: Context, request: Int, action: String): PendingIntent = PendingIntent.getService(
            context, request,
            Intent(context, CallService::class.java).setAction(action),
            PendingIntent.FLAG_IMMUTABLE,
        )
    }
}
