package com.segoro.terminal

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

/**
 * Foreground service that runs only while SSH sessions are open, so Android neither freezes nor
 * kills the process (and its sockets) when the app is in the background or the screen is off.
 * The sessions themselves stay in [MainActivity]'s tabs.
 */
class SshKeepAliveService : Service() {
    companion object {
        private const val CHANNEL_ID = "ssh_sessions"
        private const val NOTIFICATION_ID = 1
        private const val EXTRA_COUNT = "count"

        /** Match the service to the number of open (or connecting) SSH sessions. */
        fun update(context: Context, sessionCount: Int) {
            val intent = Intent(context, SshKeepAliveService::class.java)
            if (sessionCount == 0) {
                context.stopService(intent)
                return
            }
            // Refused only when the app is already in the background without a running service
            runCatching { context.startService(intent.putExtra(EXTRA_COUNT, sessionCount)) }
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notification = buildNotification(intent?.getIntExtra(EXTRA_COUNT, 1) ?: 1)
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (_: IllegalStateException) { // Not allowed to go foreground from the background
            stopSelf()
            return START_NOT_STICKY
        }
        if (wakeLock == null) {
            // Without this the CPU sleeps with the screen off and SSH keepalives stop
            wakeLock = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "segoro:ssh")
                .apply {
                    setReferenceCounted(false)
                    acquire()
                }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        wakeLock?.release()
        wakeLock = null
        super.onDestroy()
    }

    private fun buildNotification(count: Int): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "SSH sessions", NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_terminal)
            .setContentTitle(if (count == 1) "1 SSH session open" else "$count SSH sessions open")
            .setContentText("Running in the background. Tap to return.")
            .setContentIntent(open)
            .setOngoing(true)
            .build()
    }
}
