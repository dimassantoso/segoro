package com.segoro.terminal.session

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Monitors default network connectivity transitions so key-based SSH sessions
 * can auto-reconnect cleanly after Wi-Fi / cellular switches.
 */
class NetworkMonitor(
    context: Context,
    private val onNetworkRestored: () -> Unit
) {
    private val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val registered = AtomicBoolean(false)
    @Volatile private var wasLost = false

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            if (wasLost) {
                wasLost = false
                mainHandler.postDelayed({ onNetworkRestored() }, 1200L)
            }
        }

        override fun onLost(network: Network) {
            wasLost = true
        }
    }

    fun start() {
        if (registered.compareAndSet(false, true)) {
            runCatching { cm?.registerDefaultNetworkCallback(callback) }
        }
    }

    fun stop() {
        if (registered.compareAndSet(true, false)) {
            runCatching { cm?.unregisterNetworkCallback(callback) }
            mainHandler.removeCallbacksAndMessages(null)
        }
    }
}
