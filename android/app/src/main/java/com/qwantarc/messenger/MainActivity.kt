package com.qwantarc.messenger

import android.Manifest
import android.app.ActivityManager
import android.app.PictureInPictureParams
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.util.Rational
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.biometric.BiometricPrompt
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import com.qwantarc.messenger.calls.CallNotifications
import com.qwantarc.messenger.calls.Calls
import com.qwantarc.messenger.calls.OngoingCall
import com.qwantarc.messenger.media.MediaLimits
import com.qwantarc.messenger.push.Notifier
import com.qwantarc.messenger.push.Push
import com.qwantarc.messenger.push.Reminders
import com.qwantarc.messenger.ui.CallActions
import com.qwantarc.messenger.ui.FloatingCall
import com.qwantarc.messenger.ui.FloatingShape
import com.qwantarc.messenger.ui.HourCycle
import com.qwantarc.messenger.ui.LocalCallActions
import com.qwantarc.messenger.ui.LocalPickers
import com.qwantarc.messenger.ui.LockScreen
import com.qwantarc.messenger.ui.MessengerTheme
import com.qwantarc.messenger.ui.MessengerUi
import com.qwantarc.messenger.ui.Pickers
import com.qwantarc.messenger.ui.WithCall
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** A FragmentActivity because the fingerprint and screen lock prompt needs one. */
class MainActivity : FragmentActivity() {
    private val model: AppViewModel by viewModels()
    private val lock: AppLock get() = model.lock
    private lateinit var prompt: BiometricPrompt

    /** Whatever the answer, Settings shows where notifications stand. */
    private val askToNotify = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    // The phone's own pickers are registered here, not in the screens: their
    // answers arrive even if the screen that asked has gone meanwhile, behind
    // the app lock or a rotation. Each goes to the view model, which knows
    // which chat it was for.
    private val mediaPicker = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(MediaLimits.FILES)) {
        model.picked(it)
    }
    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { model.pickedFiles(it) }

    /** Once allowed, they hold the button again. */
    private val microphonePermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    /** What to do once a call has been allowed what it needs; told whether that includes the camera. */
    private var onceAllowed: ((camera: Boolean) -> Unit)? = null
    private val callPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        val go = onceAllowed
        onceAllowed = null
        if (Calls.hasMicrophone(this)) go?.invoke(Calls.hasCamera(this)) else model.showToast("Calls need the microphone: allow it in Android settings")
    }

    private val callActions = object : CallActions {
        override fun call(conversationId: String, video: Boolean) = needing(video) { camera -> model.startCall(conversationId, video, camera) }

        override fun answer(callId: String, video: Boolean) = needing(video) { camera ->
            Calls.answer(callId, video && camera)
            if (video && !camera) Calls.note(NO_CAMERA)
        }

        override fun turnCameraOn() = needing(video = true) { camera -> if (camera) Calls.setCamera(true) else Calls.note(NO_CAMERA) }
    }

    /** Asks for the microphone, and for video the camera, unless they're allowed. A call goes ahead without the camera. */
    private fun needing(video: Boolean, go: (camera: Boolean) -> Unit) {
        val missing = buildList {
            if (!Calls.hasMicrophone(this@MainActivity)) add(Manifest.permission.RECORD_AUDIO)
            if (video && !Calls.hasCamera(this@MainActivity)) add(Manifest.permission.CAMERA)
        }
        if (missing.isEmpty()) return go(true)
        onceAllowed = go
        callPermissions.launch(missing.toTypedArray())
    }

    private val pickers = object : Pickers {
        override fun pickPhotosAndVideos(tray: String) {
            model.pickingFor(tray)
            mediaPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
        }

        override fun pickFiles(tray: String) {
            model.pickingFor(tray)
            filePicker.launch(arrayOf("*/*"))
        }

        override fun askForMicrophone() = microphonePermission.launch(Manifest.permission.RECORD_AUDIO)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Edge to edge, and both bars clear: they show the surface under
        // them. Their icons follow the theme (MessengerTheme).
        enableEdgeToEdge(
            statusBarStyle = androidx.activity.SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT),
            navigationBarStyle = androidx.activity.SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT),
        )
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.Q) {
            window.isNavigationBarContrastEnforced = false
        }
        // Created here so a result that arrives after rotation reaches the new activity.
        prompt = BiometricPrompt(this, ContextCompat.getMainExecutor(this), PromptCallback())
        // A locked chat opens after its own prompt.
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                lock.chatToOpen.collect { chat -> if (chat != null) unlockChat(chat.first, chat.second) }
            }
        }
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.CREATED) {
                lock.state.collect { applyScreenPrivacy(it) }
            }
        }
        // Each time the app comes back with an account: check in with the
        // push distributor, as UnifiedPush asks apps to.
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                model.state.map { it.phase == Phase.Ready }.distinctUntilChanged().collect { ready ->
                    if (ready) {
                        Push.start(this@MainActivity)
                        askToNotifyOnce()
                    }
                }
            }
        }
        // Not when the activity is recreated: the chat was opened the first time.
        if (savedInstanceState == null) {
            openFromNotification(intent)
            answerFromNotification(intent)
        }
        setContent {
            MessengerTheme(model.appearance) {
                FloatingShape(::float)
                // Nothing else of the app is there then: a chat's open sheet
                // would come along as well. It gets back what it had.
                val saved = rememberSaveableStateHolder()
                if (floating.value) FloatingCall(model) else saved.SaveableStateProvider("app") { WholeApp() }
            }
        }
    }

    @Composable
    private fun WholeApp() {
        val lockState by lock.state.collectAsStateWithLifecycle()
        val call by Calls.ongoing.collectAsStateWithLifecycle()
        // A call shows over the app lock too: it gives away no chats.
        CompositionLocalProvider(LocalCallActions provides callActions) {
            WithCall(model) {
                if (lockState.locked || lockState.welcoming) {
                    LockScreen(
                        lockState,
                        waits = call.isInFront,
                        onUnlock = { authenticate(AppLock.Purpose.UNLOCK) },
                        onPasscode = { authenticate(AppLock.Purpose.UNLOCK, credentialOnly = true) },
                        onWelcomed = { lock.welcomed() },
                    )
                } else {
                    CompositionLocalProvider(LocalPickers provides pickers) {
                        MessengerUi(model, lockState) { authenticate(AppLock.Purpose.TURN_ON) }
                    }
                    com.qwantarc.messenger.ui.ChatUnlockCard(chatUnlock.value)
                }
            }
        }
        // Hide in recent apps: the splash's settled frame over everything
        // while we're away (FLAG_SECURE blanks the thumbnail itself).
        if (covered.value && lockState.hideInRecents) {
            androidx.compose.runtime.CompositionLocalProvider(com.qwantarc.messenger.ui.LocalHoldStill provides true) {
                com.qwantarc.messenger.ui.SplashScreen(failure = null, slow = false, retry = {})
            }
        }
    }

    override fun onStart() {
        super.onStart()
        HourCycle.read(this)
        follow(started = true, floats = isInPictureInPictureMode)
    }

    /** What there is to see of the app changed: itself, its call over other apps, or nothing. */
    private fun follow(started: Boolean, floats: Boolean) {
        val onScreen = started && !floats
        // Rotating the screen may recreate the activity; that isn't leaving the app.
        if (onScreen) lock.appCameBack() else if (!isChangingConfigurations) lock.appWentAway()
        AppVisibility.floating.value = started && floats
        model.setForeground(onScreen)
    }

    // ---- the call over other apps ----

    /** All there is of the app is its call, in the system's own small window. */
    private val floating = androidx.compose.runtime.mutableStateOf(false)

    /** What shape that window should have; null while there's no call to take along. */
    private var floatingShape: Rational? = null

    private fun float(shape: Rational?) {
        if (shape == floatingShape || !packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
        floatingShape = shape
        setPictureInPictureParams(floatingParams())
        // The call is over, and with it what the window is for.
        if (shape == null && isInPictureInPictureMode) moveTaskToBack(true)
    }

    private fun floatingParams() = PictureInPictureParams.Builder().apply {
        floatingShape?.let(::setAspectRatio)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) setAutoEnterEnabled(floatingShape != null)
    }.build()

    /** Before Android 12, which does it by itself. */
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || floatingShape == null || isCovered()) return
        // Not where the person doesn't allow it.
        runCatching { enterPictureInPictureMode(floatingParams()) }
    }

    /** A picker or a question is coming up over it, which isn't leaving. */
    private fun isCovered() = getSystemService(ActivityManager::class.java).appTasks.map { it.taskInfo }.any {
        @Suppress("DEPRECATION")
        val id = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) it.taskId else it.persistentId
        id == taskId && it.numActivities > 1
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        floating.value = isInPictureInPictureMode
        // Closed there rather than opened, it has stopped already.
        if (!lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) return
        follow(started = true, floats = isInPictureInPictureMode)
        // Back to the call, even if it was put away.
        if (!isInPictureInPictureMode) Calls.setMinimized(false)
    }

    /** The call's own page is all there is to see, so there's nothing to unlock yet. */
    private val OngoingCall?.isInFront get() = this != null && !minimized

    /** Away from the app: the cover is up. */
    private val covered = androidx.compose.runtime.mutableStateOf(false)

    override fun onPause() {
        super.onPause()
        covered.value = true
    }

    override fun onResume() {
        super.onResume()
        covered.value = false
        if (!Calls.ongoing.value.isInFront && lock.shouldPromptNow()) authenticate(AppLock.Purpose.UNLOCK)
        model.syncNow()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openFromNotification(intent)
        answerFromNotification(intent)
    }

    private fun answerFromNotification(intent: Intent?) {
        val call = intent?.getStringExtra(CallNotifications.EXTRA_ANSWER) ?: return
        intent.removeExtra(CallNotifications.EXTRA_ANSWER)
        callActions.answer(call, intent.getBooleanExtra(CallNotifications.EXTRA_VIDEO, false))
    }

    private fun openFromNotification(intent: Intent?) {
        val id = intent?.getStringExtra(Notifier.EXTRA_CONVERSATION) ?: return
        val thread = intent.getStringExtra(Notifier.EXTRA_THREAD)
        intent.removeExtra(Notifier.EXTRA_CONVERSATION)
        intent.removeExtra(Notifier.EXTRA_THREAD)
        val waiting = intent.getBooleanExtra(Reminders.EXTRA_WAITING, false)
        val message = intent.getStringExtra(Reminders.EXTRA_MESSAGE)
        val later = intent.getBooleanExtra(Reminders.EXTRA_LATER, false)
        listOf(Reminders.EXTRA_WAITING, Reminders.EXTRA_MESSAGE, Reminders.EXTRA_LATER).forEach(intent::removeExtra)
        if (later && message != null) return model.postpone(id, message)
        model.openFromNotification(Destination(id, thread, waiting, message))
    }

    /**
     * Android 13 asks before an app may show notifications. Asked once, after
     * sign-up; after that, Settings links to Android's page for it.
     */
    private fun askToNotifyOnce() {
        // The designed screen before the system prompt asks now (MessengerUi).
        if (true) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !Push.isEnabled(this)) return
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        val prefs = getSharedPreferences("messenger", MODE_PRIVATE)
        if (prefs.getBoolean(KEY_ASKED_TO_NOTIFY, false)) return
        prefs.edit().putBoolean(KEY_ASKED_TO_NOTIFY, true).apply()
        askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?) = Calls.silenceWith(keyCode) || super.onKeyDown(keyCode, event)

    override fun onStop() {
        super.onStop()
        // The screen stays on while it rings, so that was the power button:
        // quiet, as with any phone that rings.
        if (!getSystemService(PowerManager::class.java).isInteractive) Calls.silence()
        follow(started = false, floats = false)
    }

    private fun authenticate(purpose: AppLock.Purpose, credentialOnly: Boolean = false) {
        if (purpose == AppLock.Purpose.UNLOCK && lock.hasNoScreenLock()) {
            lock.screenLockRemoved()
            return
        }
        if (!lock.isAvailable()) {
            lock.authenticationFailed("Set a screen lock in Android settings to use app lock.")
            return
        }
        if (!lock.startAuthenticating(purpose)) return
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle(if (purpose == AppLock.Purpose.TURN_ON) "Turn on app lock" else "Unlock Qchat")
            .setSubtitle("Use your fingerprint, face or screen lock")
            .setAllowedAuthenticators(
                if (credentialOnly && Build.VERSION.SDK_INT >= 30) androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL else AppLock.AUTHENTICATORS,
            )
            .build()
        prompt.authenticate(info)
    }

    /** The card over the app while a locked chat checks it's you: false checking, true unlocked. */
    private val chatUnlock = androidx.compose.runtime.mutableStateOf<Boolean?>(null)

    private fun unlockChat(id: String, title: String) {
        lock.chatPromptHandled()
        if (!lock.isAvailable()) {
            model.showError("Set a screen lock in Android settings to open locked chats.")
            return
        }
        val info = BiometricPrompt.PromptInfo.Builder()
            .setTitle("Open your chat with $title")
            .setSubtitle("Use your fingerprint, face or screen lock")
            .setAllowedAuthenticators(AppLock.AUTHENTICATORS)
            .build()
        chatUnlock.value = false
        BiometricPrompt(
            this,
            ContextCompat.getMainExecutor(this),
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    // A beat of "Unlocked" before the chat opens.
                    chatUnlock.value = true
                    window.decorView.postDelayed({
                        chatUnlock.value = null
                        model.openUnlocked(id)
                    }, 500)
                }

                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                    chatUnlock.value = null
                }
            },
        ).authenticate(info)
    }

    /** FLAG_SECURE keeps the app out of screenshots, screen recordings and the recent apps preview. */
    private fun applyScreenPrivacy(state: AppLock.State) {
        val hideOnly = state.hideInRecents && !state.blockScreenshots
        // Android 13 can hide the recent apps preview without blocking screenshots.
        val secure = state.blockScreenshots || (hideOnly && Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU)
        if (secure) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(!state.hideInRecents)
        }
    }

    private companion object {
        const val KEY_ASKED_TO_NOTIFY = "askedToNotify"
    }

    private inner class PromptCallback : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
            lock.authenticated()
        }

        override fun onAuthenticationFailed() {
            lock.missed()
        }

        override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
            when (errorCode) {
                BiometricPrompt.ERROR_USER_CANCELED,
                BiometricPrompt.ERROR_NEGATIVE_BUTTON -> lock.authenticationFailed(null)
                // The system closed it, usually because the app went to the background.
                BiometricPrompt.ERROR_CANCELED -> {
                    lock.authenticationFailed(null)
                    lock.allowPromptAgain()
                }
                BiometricPrompt.ERROR_NO_DEVICE_CREDENTIAL ->
                    if (lock.purpose == AppLock.Purpose.UNLOCK) {
                        lock.screenLockRemoved()
                    } else {
                        lock.authenticationFailed("Set a screen lock in Android settings to use app lock.")
                    }
                else -> lock.authenticationFailed(errString.toString())
            }
        }
    }
}
