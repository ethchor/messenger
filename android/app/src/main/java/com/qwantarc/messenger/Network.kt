package com.qwantarc.messenger

import android.content.Context
import android.net.ConnectivityManager
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.launch

/**
 * The connection of the phone. When it goes, comes back or is another one,
 * nothing that was open over the last one will answer any more.
 */
object Network {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var watching = false

    /** The one in use, once Android has said. */
    private var current: android.net.Network? = null
    private var known = false

    /** Whether there's a connection now, each time that changed or it's another one. */
    private val _changes = MutableSharedFlow<Boolean>(extraBufferCapacity = 4, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val changes: SharedFlow<Boolean> = _changes.asSharedFlow()

    /** Whether the phone has a connection at all, as far as it has said. */
    val isConnected: Boolean get() = !known || current != null

    fun watch(context: Context) {
        val app = context.applicationContext
        scope.launch {
            if (watching) return@launch
            watching = true
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: android.net.Network) = change(network)

                override fun onLost(network: android.net.Network) = change(null)
            }
            runCatching { app.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback) }
                .onFailure { Log.w("Network", "can't watch the connection", it) }
        }
    }

    /** Called on a thread of Android's. */
    private fun change(network: android.net.Network?) {
        scope.launch {
            val first = !known && network != null
            known = true
            if (network == current) return@launch
            current = network
            // The one there was all along.
            if (first) return@launch
            MessengerCore.client?.networkChanged()
            if (network != null) Sending.startOver()
            _changes.tryEmit(network != null)
        }
    }
}
