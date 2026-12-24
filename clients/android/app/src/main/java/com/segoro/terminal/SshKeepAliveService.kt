package com.segoro.terminal

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import com.segoro.terminal.session.SessionRegistry

/**
 * Foreground service that runs while SSH sessions are open or connecting, holding both a
 * partial CPU wake lock and a low-latency Wi-Fi lock so Android keeps SSH sockets alive
 * when the app is backgrounded or the screen turns off.
 * Preserves `com.segoro.terminal.SshKeepAliveService` component identity for clean APK upgrades.
 */
class SshKeepAliveService : Service() {
    companion object {
        private const val CHANNEL_ID = "ssh_sessions"
        private const val NOTIFICATION_ID = 1
        private const val EXTRA_COUNT = "count"
        private const val ACTION_DISCONNECT_ALL = "com.segoro.terminal.ACTION_DISCONNECT_ALL"

        /** Match the service lifecycle to the number of open or connecting SSH sessions. */
        fun update(context: Context, sessionCount: Int) {
            val appCtx = context.applicationContext
            val intent = Intent(appCtx, SshKeepAliveService::class.java)
            if (sessionCount <= 0) {
                runCatching { appCtx.stopService(intent) }
                return
            }
            intent.putExtra(EXTRA_COUNT, sessionCount)
            runCatching {
                appCtx.startForegroundService(intent)
            }.onFailure {
                runCatching { appCtx.startService(intent) }
            }
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_DISCONNECT_ALL) {
            SessionRegistry.disconnectAllSsh()
            releaseLocks()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }

        val count = (intent?.getIntExtra(EXTRA_COUNT, -1) ?: -1).let {
            if (it >= 0) it else SessionRegistry.activeSshCount()
        }.coerceAtLeast(1)

        val notification = buildNotification(count)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (_: IllegalStateException) {
            stopSelf()
            return START_NOT_STICKY
        }

        acquireLocks()
        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (SessionRegistry.activeSshCount() <= 0) {
            releaseLocks()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        releaseLocks()
        super.onDestroy()
    }

    private fun acquireLocks() {
        if (wakeLock == null) {
            runCatching {
                wakeLock = getSystemService(PowerManager::class.java)
                    ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "segoro:ssh")
                    ?.apply {
                        setReferenceCounted(false)
                        acquire()
                    }
            }
        }
        if (wifiLock == null) {
            runCatching {
                val wifiMode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    @Suppress("DEPRECATION")
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF
                }
                wifiLock = applicationContext.getSystemService(WifiManager::class.java)
                    ?.createWifiLock(wifiMode, "segoro:ssh-wifi")
                    ?.apply {
                        setReferenceCounted(false)
                        acquire()
                    }
            }
        }
    }

    private fun releaseLocks() {
        runCatching { if (wakeLock?.isHeld == true) wakeLock?.release() }
        wakeLock = null
        runCatching { if (wifiLock?.isHeld == true) wifiLock?.release() }
        wifiLock = null
    }

    private fun buildNotification(count: Int): Notification {
        getSystemService(NotificationManager::class.java)?.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "SSH sessions", NotificationManager.IMPORTANCE_LOW)
        )
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val openPending = PendingIntent.getActivity(
            this, 0, openIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        val disconnectIntent = Intent(this, SshKeepAliveService::class.java).apply {
            action = ACTION_DISCONNECT_ALL
        }
        val disconnectPending = PendingIntent.getService(
            this, 1, disconnectIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        val disconnectAction = Notification.Action.Builder(
            null,
            "Disconnect all",
            disconnectPending
        ).build()

        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_terminal)
            .setContentTitle(if (count == 1) "1 SSH session active" else "$count SSH sessions active")
            .setContentText("Running in background. Tap to return.")
            .setContentIntent(openPending)
            .addAction(disconnectAction)
            .setOngoing(true)
            .build()
    }
}
