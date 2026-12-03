package com.aegislan.app.data

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.aegislan.app.MainActivity
import com.aegislan.app.OpenTabRequest
import com.aegislan.app.R

/** A finished transfer, as reported by the ViewModel's real state
 *  transitions (download DONE/FAILED in enqueueDownload, per-file
 *  upload success/failure in upload). CANCELLED never produces an
 *  event — the user cancelled it themselves. */
data class TransferEvent(
    val kind: Kind,
    val outcome: Outcome,
    val fileName: String,
    val sizeBytes: Long = 0,
    /** Short reason class for failures (the ViewModel's friendly()
     *  strings) — never a stack trace. */
    val reason: String? = null,
) {
    enum class Kind { DOWNLOAD, UPLOAD }
    enum class Outcome { COMPLETED, FAILED }
}

/** One notification to post, fully decided (id, title, text, tap tab). */
data class PlannedNotification(
    val id: Int,
    val title: String,
    val text: String,
    /** Vault tab to open on tap: 1 = Downloads, 2 = Activity. */
    val tab: Int,
)

/**
 * Pure notification decision logic (v2.2.3, user order: "upload ar
 * download complete hole bolbe" — announce finished transfers).
 * JVM-testable: no Android types.
 *
 * Rules:
 *  - Toggle off or permission missing → nothing is planned/posted.
 *  - Events are grouped by (kind, outcome). A group of one keeps its
 *    individual notification; a group of several collapses into ONE
 *    summary ("3 downloads complete") — a multi-select batch must not
 *    flood the shade. Failures group the same way.
 *  - Ids are stable per (kind, outcome): a later post of the same
 *    class replaces the earlier one instead of stacking forever.
 */
object TransferNotifyDecider {
    const val TAB_DOWNLOADS = 1
    const val TAB_ACTIVITY = 2

    fun gateOpen(enabled: Boolean, permissionGranted: Boolean): Boolean =
        enabled && permissionGranted

    fun notificationId(kind: TransferEvent.Kind, outcome: TransferEvent.Outcome): Int =
        when (kind to outcome) {
            TransferEvent.Kind.DOWNLOAD to TransferEvent.Outcome.COMPLETED -> 4101
            TransferEvent.Kind.DOWNLOAD to TransferEvent.Outcome.FAILED -> 4102
            TransferEvent.Kind.UPLOAD to TransferEvent.Outcome.COMPLETED -> 4103
            TransferEvent.Kind.UPLOAD to TransferEvent.Outcome.FAILED -> 4104
            else -> 4100
        }

    fun tabFor(kind: TransferEvent.Kind): Int = when (kind) {
        TransferEvent.Kind.DOWNLOAD -> TAB_DOWNLOADS
        TransferEvent.Kind.UPLOAD -> TAB_ACTIVITY
    }

    fun plan(events: List<TransferEvent>): List<PlannedNotification> =
        events.groupBy { it.kind to it.outcome }.map { (key, group) ->
            val (kind, outcome) = key
            val noun = if (kind == TransferEvent.Kind.DOWNLOAD) "download" else "upload"
            if (group.size == 1) {
                val e = group.single()
                when (outcome) {
                    TransferEvent.Outcome.COMPLETED -> PlannedNotification(
                        id = notificationId(kind, outcome),
                        title = "${noun.replaceFirstChar { it.uppercase() }} complete",
                        text = if (kind == TransferEvent.Kind.DOWNLOAD && e.sizeBytes > 0) {
                            "${e.fileName} · ${formatSize(e.sizeBytes)}"
                        } else {
                            e.fileName
                        },
                        tab = tabFor(kind),
                    )
                    TransferEvent.Outcome.FAILED -> PlannedNotification(
                        id = notificationId(kind, outcome),
                        title = "${noun.replaceFirstChar { it.uppercase() }} failed",
                        text = listOfNotNull(
                            e.fileName,
                            e.reason?.takeIf { it.isNotBlank() }?.let { truncate(it) },
                        ).joinToString(" — "),
                        tab = tabFor(kind),
                    )
                }
            } else {
                val names = group.joinToString(", ") { it.fileName }
                when (outcome) {
                    TransferEvent.Outcome.COMPLETED -> PlannedNotification(
                        id = notificationId(kind, outcome),
                        title = "${group.size} ${noun}s complete",
                        text = truncate(names),
                        tab = tabFor(kind),
                    )
                    TransferEvent.Outcome.FAILED -> PlannedNotification(
                        id = notificationId(kind, outcome),
                        title = "${group.size} ${noun}s failed",
                        text = truncate(names),
                        tab = tabFor(kind),
                    )
                }
            }
        }

    private fun truncate(s: String, max: Int = 90): String =
        if (s.length <= max) s else s.take(max - 1).trimEnd() + "…"

    private fun formatSize(bytes: Long): String {
        if (bytes < 1024) return "$bytes B"
        val units = listOf("KB", "MB", "GB", "TB")
        var value = bytes.toDouble()
        var unit = "B"
        for (u in units) {
            if (value < 1024) break
            value /= 1024
            unit = u
        }
        return if (value >= 100) "%.0f %s".format(value, unit)
        else "%.1f %s".format(value, unit)
    }
}

/**
 * Posts transfer notifications. Events are buffered briefly
 * ([BURST_WINDOW_MS]) so a batch finishing together is planned as one
 * burst by [TransferNotifyDecider] instead of a flood.
 *
 * Transfers are process-bound (viewModelScope) in this app — there is
 * no foreground service — so notifications fire while the process
 * lives; nothing here re-architects the transfer engine.
 */
class TransferNotifier(
    private val context: Context,
    private val enabledProvider: () -> Boolean,
) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val pending = mutableListOf<TransferEvent>()
    private var flushScheduled = false

    init {
        ensureChannel()
    }

    fun onEvent(event: TransferEvent) {
        synchronized(pending) {
            pending.add(event)
            if (!flushScheduled) {
                flushScheduled = true
                mainHandler.postDelayed(::flush, BURST_WINDOW_MS)
            }
        }
    }

    private fun flush() {
        val events: List<TransferEvent>
        synchronized(pending) {
            events = pending.toList()
            pending.clear()
            flushScheduled = false
        }
        if (events.isEmpty()) return
        if (!TransferNotifyDecider.gateOpen(enabledProvider(), permissionGranted())) return
        val manager = NotificationManagerCompat.from(context)
        for (planned in TransferNotifyDecider.plan(events)) {
            val intent = Intent(context, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP
                putExtra(OpenTabRequest.EXTRA_TAB, planned.tab)
            }
            val pendingIntent = PendingIntent.getActivity(
                context,
                planned.tab,
                intent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val notification = NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_launcher_foreground_mono)
                .setContentTitle(planned.title)
                .setContentText(planned.text)
                .setStyle(NotificationCompat.BigTextStyle().bigText(planned.text))
                .setContentIntent(pendingIntent)
                .setAutoCancel(true)
                .setPriority(NotificationCompat.PRIORITY_DEFAULT)
                .build()
            try {
                manager.notify(planned.id, notification)
            } catch (_: SecurityException) {
                // Permission revoked between the check and the post:
                // transfers themselves are unaffected — stay silent.
            }
        }
    }

    fun permissionGranted(): Boolean {
        if (Build.VERSION.SDK_INT >= 33) {
            val granted = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) == PackageManager.PERMISSION_GRANTED
            if (!granted) return false
        }
        return NotificationManagerCompat.from(context).areNotificationsEnabled()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT < 26) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(CHANNEL_ID) == null) {
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ID,
                    "Transfers",
                    NotificationManager.IMPORTANCE_DEFAULT,
                ).apply {
                    description = "Finished uploads and downloads"
                },
            )
        }
    }

    companion object {
        const val CHANNEL_ID = "transfers"
        const val BURST_WINDOW_MS = 1200L
    }
}
