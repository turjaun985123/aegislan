package com.aegislan.app.hosting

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
import androidx.core.app.NotificationCompat
import com.aegislan.app.MainActivity
import com.aegislan.app.R
import java.util.concurrent.Executors

/**
 * Foreground service that owns the hosted native server (v2.4.0).
 *
 * The native server runs on its own threads inside this process; the
 * service exists so Android keeps the process (and the Wi-Fi radio)
 * alive while the user is elsewhere — hosting survives the UI being
 * swiped away, and only an explicit Stop (here, or the notification
 * action) ends it. Start/stop are explicit from the UI only.
 *
 * While hosting it holds a Wi-Fi lock (so the radio does not sleep
 * through requests), a multicast lock (so LAN discovery broadcasts
 * reach the server) and a partial wake lock (so the CPU answers
 * connections with the screen off) — all released on stop.
 */
class HostingService : Service() {
    companion object {
        const val ACTION_START = "com.aegislan.app.hosting.START"
        const val ACTION_STOP = "com.aegislan.app.hosting.STOP"
        private const val CHANNEL_ID = "hosting"
        private const val NOTIFICATION_ID = 4201
    }

    private val executor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "aegislan-hosting-service").apply { isDaemon = true }
    }

    @Volatile
    private var nativeRunning = false
    private var wifiLock: WifiManager.WifiLock? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        HostingManager.init(this)
        val manager = getSystemService(NotificationManager::class.java)
        if (manager.getNotificationChannel(CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    "Vault hosting",
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = "Shown while this phone is hosting a vault"
                },
            )
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopHosting()
                return START_NOT_STICKY
            }
            ACTION_START -> startHosting()
            null -> {
                // System restart of a sticky service: resume only if
                // the previous session ended while hosting.
                if (HostingManager.wasHosting(this)) {
                    startHosting()
                } else {
                    stopSelf()
                    return START_NOT_STICKY
                }
            }
        }
        return START_STICKY
    }

    private fun startHosting() {
        if (nativeRunning) {
            updateNotification()
            return
        }
        // Foreground first (startForegroundService contract), with a
        // "starting" notification; the real address replaces it once
        // the native server is bound.
        goForeground(buildNotification("Starting…"))
        executor.execute {
            val path = HostingManager.folderPath(this)
            val error = NativeServer.start(path, HostingManager.HOST_PORT)
            if (error == null) {
                nativeRunning = true
                acquireLocks()
                HostingManager.onNativeStarted(this)
                updateNotification()
            } else {
                HostingManager.onNativeFailed(this, error)
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
    }

    private fun stopHosting() {
        executor.execute {
            NativeServer.stop()
            nativeRunning = false
            releaseLocks()
            HostingManager.onNativeStopped(this)
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
    }

    override fun onDestroy() {
        if (nativeRunning) {
            NativeServer.stop()
            nativeRunning = false
        }
        releaseLocks()
        executor.shutdown()
        super.onDestroy()
    }

    // --- Notification -------------------------------------------------

    private fun goForeground(notification: Notification) {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
    }

    private fun updateNotification() {
        val status = HostStatusParser.parse(NativeServer.statusJson())
        val text = when {
            status != null && status.state == "hosting" ->
                status.url.removePrefix("http://").removePrefix("https://")
            else -> "Starting…"
        }
        getSystemService(NotificationManager::class.java)
            .notify(NOTIFICATION_ID, buildNotification(text))
    }

    private fun buildNotification(text: String): Notification {
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(
            this,
            1,
            Intent(this, HostingService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_launcher_foreground_mono)
            .setContentTitle("Hosting AegisLAN")
            .setContentText(text)
            .setContentIntent(openApp)
            .addAction(0, "Stop", stop)
            .setOngoing(true)
            .setShowWhen(false)
            .build()
    }

    // --- Locks ---------------------------------------------------------

    private fun acquireLocks() {
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        if (wifiLock == null) {
            @Suppress("DEPRECATION")
            val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            } else {
                WifiManager.WIFI_MODE_FULL
            }
            wifiLock = wifi.createWifiLock(mode, "aegislan:hosting").apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        if (multicastLock == null) {
            multicastLock = wifi.createMulticastLock("aegislan:hosting").apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        if (wakeLock == null) {
            val power = getSystemService(Context.POWER_SERVICE) as PowerManager
            wakeLock = power.newWakeLock(
                PowerManager.PARTIAL_WAKE_LOCK,
                "aegislan:hosting",
            ).apply {
                setReferenceCounted(false)
                acquire()
            }
        }
    }

    private fun releaseLocks() {
        runCatching { wifiLock?.release() }
        wifiLock = null
        runCatching { multicastLock?.release() }
        multicastLock = null
        runCatching { wakeLock?.release() }
        wakeLock = null
    }
}
