package com.aegislan.app

import com.aegislan.app.data.ConnectionState
import com.aegislan.app.data.DiscoveredServer
import com.aegislan.app.data.LogEntry
import com.aegislan.app.data.ServerInfo
import com.aegislan.app.data.VaultEntry

enum class Phase { Restoring, Disconnected, Connected }

/** User-selected theme override; SYSTEM follows the device setting. */
enum class ThemeMode { SYSTEM, LIGHT, DARK }

data class UploadProgress(
    val id: String,
    val name: String,
    val progress: Float,
    val done: Boolean = false,
    val error: String? = null,
)

enum class DownloadStatus { QUEUED, RUNNING, DONE, FAILED, CANCELLED }

data class DownloadItem(
    val id: Long,
    val entryPath: String,
    val name: String,
    val size: Long,
    val progress: Float?,
    val status: DownloadStatus,
    val contentUri: String? = null,
    val error: String? = null,
)

data class PreviewState(
    val entry: VaultEntry,
    val text: String? = null,
    val loading: Boolean = false,
)

data class AppUiState(
    val phase: Phase = Phase.Restoring,
    /**
     * Connectivity state machine (W1 contract §4), owned by the ViewModel's
     * HealthMonitor. [phase] remains the screen-routing field and is derived
     * from [connection] at each transition: Connected -> Phase.Connected;
     * AuthRequired/AuthExpired -> Phase.Disconnected with error text;
     * Checking/Reconnecting/ServerUnavailable/NetworkUnavailable keep the
     * current phase so a connected vault stays on screen, flagged [stale].
     */
    val connection: ConnectionState = ConnectionState.DISCONNECTED,
    /** True when the shown entries/info may be out of date (probe failing). */
    val stale: Boolean = false,
    val serverUrl: String = "",
    val token: String? = null,
    val info: ServerInfo? = null,
    val path: String = "/",
    val entries: List<VaultEntry> = emptyList(),
    val loading: Boolean = false,
    val error: String? = null,
    val notice: String? = null,
    val searchQuery: String = "",
    val searching: Boolean = false,
    val logs: List<LogEntry> = emptyList(),
    val logsLoading: Boolean = false,
    val uploads: List<UploadProgress> = emptyList(),
    /** Persistent downloads (W4 contract §3), newest first. */
    val downloads: List<DownloadItem> = emptyList(),
    val discovered: List<DiscoveredServer> = emptyList(),
    val discovering: Boolean = false,
    /** One-shot request for the Connect screen to focus the PIN field (pairing fallback). */
    val focusPin: Boolean = false,
    val preview: PreviewState? = null,
    /** Theme override (W7); persisted by the ViewModel in plain UI prefs. */
    val themeMode: ThemeMode = ThemeMode.SYSTEM,
    /** Transfer notifications toggle (v2.2.3); persisted like themeMode. Default ON. */
    val notifyTransfers: Boolean = true,
) {
    val canWrite: Boolean get() = info?.canWrite == true
    val connected: Boolean get() = phase == Phase.Connected
}
