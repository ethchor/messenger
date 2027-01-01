package com.qwantarc.messenger.calls

import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.ContextCompat
import androidx.lifecycle.lifecycleScope
import com.qwantarc.messenger.AppLock
import com.qwantarc.messenger.AppVisibility
import com.qwantarc.messenger.MainActivity
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.NO_CAMERA
import com.qwantarc.messenger.core.CallState
import com.qwantarc.messenger.core.CallView
import com.qwantarc.messenger.core.GroupPicture
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.push.Push
import com.qwantarc.messenger.ui.Appearance
import com.qwantarc.messenger.ui.CallActions
import com.qwantarc.messenger.ui.CallOverLock
import com.qwantarc.messenger.ui.Faces
import com.qwantarc.messenger.ui.LocalCallActions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * A call over the phone's lock screen, and nothing else of the app: who's
 * calling, and the call itself once it's answered there. The notification of
 * a call opens it while the phone is locked or its screen is dark.
 *
 * It's apart from [MainActivity] so that no chat can show by accident. What
 * needs the phone unlocked is done there: the chats, Android's questions about
 * the microphone and the camera, and a call once the phone is in use again.
 */
class CallActivity : ComponentActivity() {
    private val keyguard by lazy { getSystemService(KeyguardManager::class.java) }
    private val faces = mutableStateOf<Faces?>(null)

    private val actions = object : CallActions {
        /** There are no chats here to call from. */
        override fun call(conversationId: String, video: Boolean) = Unit

        override fun answer(callId: String, video: Boolean) {
            if (!keyguard.isKeyguardLocked || !Calls.hasMicrophone(this@CallActivity)) {
                return unlock { toTheApp { putExtra(CallNotifications.EXTRA_ANSWER, callId).putExtra(CallNotifications.EXTRA_VIDEO, video) } }
            }
            val camera = video && Calls.hasCamera(this@CallActivity)
            Calls.answer(callId, camera)
            if (video && !camera) Calls.note(NO_CAMERA)
        }

        override fun turnCameraOn() = if (Calls.hasCamera(this@CallActivity)) Calls.setCamera(true) else Calls.note(NO_CAMERA)
    }

    private val phone = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // The page keeps the screen on, so it was the power button: quiet,
            // as with any phone that rings.
            if (intent.action == Intent.ACTION_SCREEN_OFF) Calls.silence() else settle(unlocked = true)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O_MR1) {
            // Later versions take these from the manifest.
            @Suppress("DEPRECATION")
            window.addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        }
        if (AppLock(this).state.value.blockScreenshots) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        val changes = IntentFilter(Intent.ACTION_SCREEN_OFF).apply { addAction(Intent.ACTION_USER_PRESENT) }
        // Exported, as unlocking is told by the lock screen, which is an app of
        // its own. Only Android can send either.
        ContextCompat.registerReceiver(this, phone, changes, ContextCompat.RECEIVER_EXPORTED)
        if (Calls.ongoing.value == null) return gone(intent)

        lifecycleScope.launch {
            combine(Calls.ongoing, AppVisibility.onScreen) { now, app -> Triple(now?.call?.state, now?.minimized, app) }
                .distinctUntilChanged().collect { settle() }
        }
        lifecycleScope.launch {
            Calls.ongoing.map { it?.call }.distinctUntilChangedBy { it?.id }.collect { if (it != null) loadFaces(it) }
        }
        val appearance = Appearance(this)
        setContent {
            CompositionLocalProvider(LocalCallActions provides actions) {
                CallOverLock(faces.value, appearance, named = Push.showsPreviews(this))
            }
        }
        if (savedInstanceState == null) answerFrom(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (Calls.ongoing.value == null) gone(intent) else answerFrom(intent)
    }

    override fun onStart() {
        super.onStart()
        AppVisibility.overLock.value = true
        settle()
    }

    override fun onStop() {
        super.onStop()
        AppVisibility.overLock.value = false
    }

    override fun onDestroy() {
        unregisterReceiver(phone)
        super.onDestroy()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?) = Calls.silenceWith(keyCode) || super.onKeyDown(keyCode, event)

    /** The answer button of the notification. */
    private fun answerFrom(intent: Intent) {
        val call = intent.getStringExtra(CallNotifications.EXTRA_ANSWER) ?: return
        intent.removeExtra(CallNotifications.EXTRA_ANSWER)
        actions.answer(call, intent.getBooleanExtra(CallNotifications.EXTRA_VIDEO, false))
    }

    /** The call was over before the page came up. If they tapped for it, the app has what there is to know. */
    private fun gone(intent: Intent) {
        if (intent.getBooleanExtra(CallNotifications.EXTRA_TAPPED, false)) toTheApp() else finishAndRemoveTask()
    }

    /** Leaves once there's nothing more to show here. */
    private fun settle(unlocked: Boolean = !keyguard.isKeyguardLocked) {
        val now = Calls.ongoing.value
        val here = AppVisibility.overLock.value
        when {
            // Over, or the app itself shows it.
            now == null || AppVisibility.onScreen.value -> finishAndRemoveTask()
            // Put away: it's the chats they want.
            now.minimized -> if (here) unlock(otherwise = { Calls.setMinimized(false) }) { toTheApp() }
            // With the phone in use, the call is the app's: there it floats
            // over the other apps, and the chats are at hand.
            here && unlocked && (now.call.state == CallState.JOINING || now.call.state == CallState.ACTIVE) -> toTheApp()
        }
    }

    private fun toTheApp(with: Intent.() -> Unit = {}) {
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_NO_ANIMATION)
                .apply(with),
        )
        finishAndRemoveTask()
    }

    /** Has the phone unlocked first, if it's locked. */
    private fun unlock(otherwise: () -> Unit = {}, go: () -> Unit) {
        if (!keyguard.isKeyguardLocked) return go()
        keyguard.requestDismissKeyguard(
            this,
            object : KeyguardManager.KeyguardDismissCallback() {
                override fun onDismissSucceeded() = go()

                override fun onDismissCancelled() = otherwise()

                override fun onDismissError() = otherwise()
            },
        )
    }

    /** Who's who, read from the core: the app's view model would bring the whole app to life. */
    private fun loadFaces(call: CallView) = lifecycleScope.launch(Dispatchers.IO) {
        val client = runCatching { MessengerCore.openExisting(applicationContext) }.getOrNull() ?: return@launch
        val chat = runCatching { client.conversations() }.getOrNull()?.firstOrNull { it.id == call.conversationId }
        val known = Faces(
            profiles = runCatching { client.profiles() }.getOrDefault(emptyList()).associateBy { it.username },
            groups = listOfNotNull(chat.takeIf { call.isGroup }).associateBy { it.id },
            myName = runCatching { client.account() }.getOrNull()?.username,
        )
        // The page waits for the caller's picture, but not for one that has
        // to be fetched first.
        val waited = launch {
            delay(PICTURE_MS)
            faces.value = faces.value ?: known
        }
        val caller = if (call.isGroup) known.withGroupPhoto(client) else known.withPhotos(client, listOfNotNull(chat?.title))
        waited.cancel()
        faces.value = caller
        if (call.isGroup) faces.value = caller.withPhotos(client, caller.profiles.keys)
    }

    private companion object {
        const val PICTURE_MS = 300L
    }
}

/** With the pictures of [people], each fetched first if it isn't on this phone. */
private fun Faces.withPhotos(client: MessengerClient, people: Collection<String>) = copy(
    photos = photos + people.filter { it !in photos && profiles[it]?.hasPhoto == true }
        .mapNotNull { name -> (profiles[name]?.photoPath ?: runCatching { client.profilePhoto(name) }.getOrNull())?.let { name to it } },
)

private fun Faces.withGroupPhoto(client: MessengerClient) = copy(
    groupPhotos = groups.values.mapNotNull { chat ->
        (chat.picture as? GroupPicture.Photo)?.let { photo -> runCatching { client.groupPhoto(chat.id) }.getOrNull()?.let { photo.id to it } }
    }.toMap(),
)
