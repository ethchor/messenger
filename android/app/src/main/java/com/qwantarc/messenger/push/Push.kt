package com.qwantarc.messenger.push

import android.app.Activity
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Base64
import android.util.Log
import com.qwantarc.messenger.MessengerCore
import com.qwantarc.messenger.Sending
import com.qwantarc.messenger.core.MessengerClient
import com.qwantarc.messenger.core.PushTarget
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.UnifiedPush

/**
 * Push notifications over UnifiedPush. A service on the phone keeps a
 * connection open and wakes Messenger when the server pushes: a distributor
 * app of the person's choice (ntfy, for one), or Google Play services, which
 * most phones have. Both hand out a Web Push address, so to the server
 * they're the same. The push says nothing; the app fetches, decrypts and
 * shows the notification itself (see [PushSyncWorker]).
 *
 * Nothing registers anywhere before the person has said yes to notifications.
 */
object Push {
    enum class Status {
        /** Turned off in Settings, or Android lets the app show none. */
        Off,

        /** Nothing on this phone can deliver pushes, or nothing they've agreed to. */
        NoDistributor,
        Connecting,
        On,

        /** The distributor or the server said no; tried again before long. */
        Failed,
    }

    private const val TAG = "Push"
    private const val PREFS = "push"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_PREVIEWS = "previews"
    private const val KEY_VAPID = "vapid"

    /** They've agreed to Google delivering. Someone who said yes before it could, hasn't. */
    private const val KEY_GOOGLE = "google"

    /** They turned notifications down themselves. */
    private const val KEY_SAID_NO = "saidNo"

    /** When Google last gave us an address that the server took. */
    private const val KEY_REGISTERED_AT = "registeredAt"

    /** How long that address is good for before we ask again. */
    private const val RENEW_AFTER_MS = 24 * 3_600_000L

    /** How long a service may take to answer; some never do. */
    private const val ANSWER_WITHIN_MS = 20_000L

    private const val GOOGLE_SERVICES = "com.google.android.gms"
    private const val FLAGS = Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP

    /** For short work that must outlive a screen (registering an endpoint). */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val _status = MutableStateFlow(Status.Off)
    val status: StateFlow<Status> = _status.asStateFlow()

    /** The account left this device; the distributor's goodbye needs no answer. */
    @Volatile
    private var forgotten = false

    /** What the server hears about us, in order: the old address goes before the new one comes. */
    private val telling = Mutex()

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** On once they've said so. Someone who had a distributor before anyone was asked has them, too. */
    fun isEnabled(context: Context) = prefs(context).getBoolean(KEY_ENABLED, service(context) != null)

    /** There's nothing to ask (see [Answer]). */
    fun isDecided(context: Context): Boolean {
        val prefs = prefs(context)
        fun said(key: String) = if (prefs.contains(key)) prefs.getBoolean(key, false) else null
        return Answer(said(KEY_ENABLED), said(KEY_SAID_NO) == true, said(KEY_GOOGLE), service(context) != null, hasGoogle(context)).isFinal
    }

    /** "Not now": nothing registers until they turn them on in Settings. */
    fun decline(context: Context) = prefs(context).edit().putBoolean(KEY_ENABLED, false).putBoolean(KEY_SAID_NO, true).apply()

    /** Show who wrote and what in notifications, or just "New message". */
    fun showsPreviews(context: Context) = prefs(context).getBoolean(KEY_PREVIEWS, true)

    fun setShowsPreviews(context: Context, value: Boolean) = prefs(context).edit().putBoolean(KEY_PREVIEWS, value).apply()

    // ---- who delivers ----

    /** The services on this phone that can deliver, by package. Ours stands for Google's. */
    fun services(context: Context): List<String> {
        val all = runCatching { UnifiedPush.getDistributors(context) }.getOrDefault(emptyList())
        return all.filter { it != context.packageName || hasGoogle(context) }
    }

    /** The one in use. */
    fun service(context: Context): String? =
        runCatching { UnifiedPush.getSavedDistributor(context) }.getOrNull()?.takeIf { !isGoogle(context, it) || hasGoogle(context) }

    /** The one in use, or the one a yes would go to: an app made for this comes before Google. */
    fun likelyService(context: Context): String? =
        service(context) ?: services(context).minByOrNull { isGoogle(context, it) }

    fun isGoogle(context: Context, service: String?) = service == context.packageName

    fun nameOf(context: Context, service: String): String {
        if (isGoogle(context, service)) return "Google"
        val pm = context.packageManager
        return runCatching { pm.getApplicationLabel(pm.getApplicationInfo(service, 0)).toString() }.getOrDefault(service)
    }

    private fun hasGoogle(context: Context) =
        runCatching { context.packageManager.getApplicationInfo(GOOGLE_SERVICES, 0).enabled }.getOrDefault(false)

    /** They picked who delivers. */
    fun use(activity: Activity, service: String) {
        val context = activity.applicationContext
        prefs(context).edit()
            .putBoolean(KEY_ENABLED, true)
            .putBoolean(KEY_GOOGLE, isGoogle(context, service))
            .remove(KEY_REGISTERED_AT)
            .apply()
        if (service != service(context)) {
            // The one so far forgets us first.
            runCatching { UnifiedPush.unregister(context) }
            UnifiedPush.saveDistributor(context, service)
        }
        _status.value = Status.Connecting
        start(activity)
    }

    /** Settles on a service, asking Android which app is the default for it if there's one. */
    private fun pick(activity: Activity, then: (Boolean) -> Unit) {
        val context = activity.applicationContext
        if (service(context) != null) return then(true)
        val apps = services(context).filterNot { isGoogle(context, it) }
        if (apps.isEmpty()) return then(pickGoogle(context))
        UnifiedPush.tryUseDefaultDistributor(activity) { found ->
            // Several, and none of them the default: any will do.
            if (!found) UnifiedPush.saveDistributor(context, apps.first())
            then(true)
        }
    }

    /** Google's service, if it's here and they've agreed to it. */
    private fun pickGoogle(context: Context): Boolean {
        if (!prefs(context).getBoolean(KEY_GOOGLE, false) || context.packageName !in services(context)) return false
        UnifiedPush.saveDistributor(context, context.packageName)
        return true
    }

    // ---- registering ----

    /**
     * Registers with the service. Called on every start, as UnifiedPush
     * recommends, so a changed or reinstalled distributor is picked up.
     */
    fun start(activity: Activity) {
        val context = activity.applicationContext
        forgotten = false
        if (!isEnabled(context)) {
            _status.value = Status.Off
            // In case it couldn't be told when they were turned off.
            scope.launch { runCatching { tellServer(context) { if (it.pushTarget() != null) it.clearPushTarget() } } }
            return
        }
        if (keepsAddress(context)) {
            _status.value = Status.On
            return
        }
        // A push would come for nothing, and the server learn for nothing who
        // they chat with. Their yes stands: this is called again as soon as
        // they're back from allowing them.
        if (!Notifier.allowed(context)) {
            _status.value = Status.Off
            return
        }
        if (_status.value != Status.On) _status.value = Status.Connecting
        runCatching {
            pick(activity) { picked -> if (picked) scope.launch { register(context) } else _status.value = Status.NoDistributor }
        }.onFailure {
            Log.w(TAG, "couldn't pick a distributor", it)
            _status.value = Status.Failed
        }
    }

    /**
     * Google is asked anew once a day, and not without a network: a try that
     * fails takes the address we had with it, and with that every push until
     * one works.
     */
    private fun keepsAddress(context: Context): Boolean {
        val registeredAt = prefs(context).getLong(KEY_REGISTERED_AT, 0)
        if (registeredAt == 0L || !isGoogle(context, service(context))) return false
        return System.currentTimeMillis() - registeredAt in 0 until RENEW_AFTER_MS || !isOnline(context)
    }

    private fun isOnline(context: Context): Boolean {
        val networks = context.getSystemService(ConnectivityManager::class.java)
        return networks.getNetworkCapabilities(networks.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true
    }

    private suspend fun register(context: Context) {
        // Someone may leave the app before there's an answer.
        PushRegisterWorker.enqueue(context)
        // The server signs its pushes with this key, so the push service
        // can tell they come from it. Kept for starts without a network.
        val vapid = runCatching { MessengerCore.openExisting(context).pushInfo().vapidPublicKey }.getOrNull()
            ?.let { Base64.encodeToString(it, FLAGS) }
            ?.also { prefs(context).edit().putString(KEY_VAPID, it).apply() }
            ?: prefs(context).getString(KEY_VAPID, null)
        // Google gives no address without it.
        if (vapid == null && isGoogle(context, service(context))) return failed(context)
        withContext(Dispatchers.Main) {
            runCatching { UnifiedPush.register(context, messageForDistributor = "New messages", vapid = vapid) }.onFailure {
                Log.w(TAG, "couldn't register with the distributor", it)
                failed(context)
            }
        }
        withTimeoutOrNull(ANSWER_WITHIN_MS) { status.first { it != Status.Connecting } } ?: failed(context)
    }

    private fun failed(context: Context, retry: Boolean = true) {
        if (!isEnabled(context)) return
        prefs(context).edit().remove(KEY_REGISTERED_AT).apply()
        _status.value = Status.Failed
        if (retry) PushRegisterWorker.enqueue(context) else PushRegisterWorker.cancel(context)
    }

    /** Another try without the app's screens. Returns whether that's settled. */
    internal suspend fun tryAgain(context: Context): Boolean {
        if (forgotten || !isEnabled(context) || !Notifier.allowed(context) || keepsAddress(context)) return true
        if (service(context) == null && !pickGoogle(context)) {
            _status.value = Status.NoDistributor
            return true
        }
        _status.value = Status.Connecting
        register(context)
        return status.value == Status.On
    }

    /** They said yes, on a page that names who would deliver. */
    fun turnOn(activity: Activity) {
        prefs(activity).edit()
            .putBoolean(KEY_ENABLED, true)
            .putBoolean(KEY_GOOGLE, isGoogle(activity, likelyService(activity)))
            .apply()
        start(activity)
    }

    fun turnOff(context: Context) {
        val app = context.applicationContext
        prefs(app).edit().putBoolean(KEY_ENABLED, false).putBoolean(KEY_SAID_NO, true).remove(KEY_REGISTERED_AT).apply()
        _status.value = Status.Off
        PushRegisterWorker.cancel(app)
        runCatching { UnifiedPush.unregister(app) }
        // The server forgets the endpoint, and the chats learn not to wake this device.
        scope.launch { runCatching { tellServer(app) { it.clearPushTarget() } } }
    }

    /** The server, and then the chats, which wake us or no longer do. */
    private suspend fun tellServer(context: Context, what: (MessengerClient) -> Unit) {
        telling.withLock { what(MessengerCore.openExisting(context)) }
        Sending.now()
    }

    /**
     * The account is leaving this device (removed, deleted or wiped): forget
     * the distributor and the settings here. The server has forgotten the
     * endpoint already, or will when the push service says it's gone.
     */
    fun forget(context: Context) {
        val app = context.applicationContext
        forgotten = true
        _status.value = Status.Off
        PushRegisterWorker.cancel(app)
        runCatching { UnifiedPush.unregister(app) }
        runCatching { UnifiedPush.removeDistributor(app) }
        prefs(app).edit().clear().apply()
    }

    internal fun onEndpoint(context: Context, url: String, pubKey: String, auth: String) {
        if (!isEnabled(context)) return
        scope.launch {
            val target = PushTarget.Webpush(
                endpoint = url,
                p256dh = Base64.decode(pubKey, FLAGS),
                auth = Base64.decode(auth, FLAGS),
            )
            // Turned off by the time it's their turn? Then the server needn't know it.
            runCatching { tellServer(context) { if (isEnabled(context)) it.setPushTarget(target) } }
                .onSuccess {
                    if (!isEnabled(context)) return@launch
                    prefs(context).edit().putLong(KEY_REGISTERED_AT, System.currentTimeMillis()).apply()
                    _status.value = Status.On
                    PushRegisterWorker.cancel(context)
                }
                .onFailure {
                    Log.w(TAG, "the server didn't take the push endpoint", it)
                    failed(context)
                }
        }
    }

    internal fun onUnencryptedEndpoint() {
        Log.w(TAG, "the distributor gave an endpoint without Web Push keys; it's too old")
        _status.value = Status.Failed
    }

    internal fun onRegistrationFailed(context: Context, reason: FailedReason) {
        Log.w(TAG, "push registration failed: $reason")
        // Some wait for the person to do something in the distributor's app.
        failed(context, retry = reason != FailedReason.ACTION_REQUIRED)
    }

    /** The distributor dropped the registration (uninstalled, or the person removed it there). */
    internal fun onUnregistered(context: Context) {
        if (forgotten || !prefs(context).getBoolean(KEY_ENABLED, true)) return
        // They still want them, and are asked about Google if that's what is left.
        prefs(context).edit().putBoolean(KEY_ENABLED, true).apply()
        scope.launch { runCatching { tellServer(context) { it.clearPushTarget() } } }
        failed(context)
    }
}
