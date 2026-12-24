package com.segoro.terminal

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import com.segoro.terminal.session.SessionRegistry

/**
 * Foreground service that runs while SSH sessions are open or connecting, so Android keeps
 * the process and its sockets when the app is backgrounded or the screen turns off.
 * It holds no lasting wake or Wi-Fi lock: the phone may sleep, incoming data wakes it, and
 * an alarm wakes it briefly now and then so routers do not forget an idle connection.
 * Preserves `com.segoro.terminal.SshKeepAliveService` component identity for clean APK upgrades.
 */
class SshKeepAliveService : Service() {
    companion object {
        private const val CHANNEL_ID = "ssh_sessions"
        private const val NOTIFICATION_ID = 1
        private const val EXTRA_COUNT = "count"
        private const val ACTION_DISCONNECT_ALL = "com.segoro.terminal.ACTION_DISCONNECT_ALL"
        private const val ACTION_KEEP_ALIVE = "com.segoro.terminal.ACTION_KEEP_ALIVE"
        private const val KEEP_ALIVE_EVERY_MS = 4 * 60_000L
        private const val KEEP_ALIVE_AWAKE_MS = 3_000L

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

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_DISCONNECT_ALL) {
            SessionRegistry.disconnectAllSsh()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }

        if (intent?.action == ACTION_KEEP_ALIVE) {
            if (SessionRegistry.activeSshCount() <= 0) {
                stopSelf()
                return START_NOT_STICKY
            }
            sendKeepAlive()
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

        scheduleKeepAlive()
        // Sessions die with the process, so there is nothing to restart for.
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (SessionRegistry.activeSshCount() <= 0) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        getSystemService(AlarmManager::class.java)?.cancel(keepAliveIntent())
        super.onDestroy()
    }

    private fun keepAliveIntent(): PendingIntent = PendingIntent.getService(
        this, 2, Intent(this, SshKeepAliveService::class.java).setAction(ACTION_KEEP_ALIVE),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    )

    private fun scheduleKeepAlive() {
        getSystemService(AlarmManager::class.java)?.setAndAllowWhileIdle(
            AlarmManager.ELAPSED_REALTIME_WAKEUP,
            SystemClock.elapsedRealtime() + KEEP_ALIVE_EVERY_MS,
            keepAliveIntent()
        )
    }

    /** Sends one small packet per session. The lock lets go by itself after a few seconds. */
    private fun sendKeepAlive() {
        runCatching {
            getSystemService(PowerManager::class.java)
                ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "segoro:keepalive")
                ?.acquire(KEEP_ALIVE_AWAKE_MS)
        }
        SessionRegistry.pingAllSsh()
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
