package com.aegislan.app

import android.app.Application
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.StatFs
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.aegislan.app.data.ApiClient
import com.aegislan.app.data.ApiException
import com.aegislan.app.data.ConnectionState
import com.aegislan.app.data.DownloadStore
import com.aegislan.app.data.FailureKind
import com.aegislan.app.data.LanDiscovery
import com.aegislan.app.data.SavedSession
import com.aegislan.app.data.ScanResult
import com.aegislan.app.data.ServerInfo
import com.aegislan.app.data.TokenStore
import com.aegislan.app.data.TransferEvent
import com.aegislan.app.data.TransferNotifier
import com.aegislan.app.data.VaultEntry
import com.aegislan.app.data.backoffDelayMs
import com.aegislan.app.data.classifyHttp
import com.aegislan.app.data.dedupeName
import com.aegislan.app.data.sanitizeDownloadName
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.UUID

class AegisViewModel(app: Application) : AndroidViewModel(app) {
    private val tokenStore = TokenStore(app)

    // Theme override (W7): a non-sensitive UI preference, so it lives in
    // plain SharedPreferences — NOT in TokenStore, which is for secrets.
    private val uiPrefs = app.getSharedPreferences("aegislan.ui", Context.MODE_PRIVATE)

    private val _state = MutableStateFlow(AppUiState())
    val state: StateFlow<AppUiState> = _state.asStateFlow()

    private var api: ApiClient? = null

    // ---- Connectivity (W5, contract §4) ----
    /** Last `instance_id` seen from /api/info; a change means the server restarted. */
    private var lastInstanceId: String? = null

    /** Attach that failed on transport and must be retried by the HealthMonitor. */
    private var pendingAttach: PendingAttach? = null

    /** Last word from the NetworkCallback; false means the device has no network. */
    @Volatile
    private var networkAvailable: Boolean = true

    /** Deterministic jitter seed for reconnect backoff, derived from the server URL. */
    private var probeSeed: Long = 0L

    private val health = HealthMonitor()

    private val connectivityManager: ConnectivityManager? =
        app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager

    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            networkAvailable = true
            onNetworkAvailable()
        }

        override fun onLost(network: Network) {
            networkAvailable = false
            onNetworkLost()
        }

        override fun onUnavailable() {
            networkAvailable = false
            onNetworkLost()
        }
    }

    private data class PendingAttach(val url: String, val token: String?)

    // ---- Downloads (W4, contract §3) ----
    private val downloadJobs = mutableMapOf<Long, Job>()
    private val downloadEntries = mutableMapOf<Long, VaultEntry>()
    private val pendingOpenIds = mutableSetOf<Long>()
    private var nextDownloadId = 1L
    private val downloadStore: DownloadStore by lazy { DownloadStore(getApplication()) }

    init {
        // NetworkCallback lives for the ViewModel's lifetime, which here is
        // the app lifetime (MainActivity holds the only ViewModel), so it is
        // deliberately never unregistered. Registration is guarded: without
        // ACCESS_NETWORK_STATE or on OEM quirks the state machine still works
        // purely off probe results.
        runCatching { connectivityManager?.registerDefaultNetworkCallback(networkCallback) }
        _state.update {
            it.copy(
                themeMode = readThemeMode(),
                notifyTransfers = uiPrefs.getBoolean("notify_transfers", true),
            )
        }
        restoreSession()
    }

    // ---- Transfer notifications (v2.2.3) ----
    // Events are emitted ONLY from the real transfer state transitions
    // below (download DONE/FAILED in enqueueDownload, per-file upload
    // success/failure in upload) — no parallel tracker. CANCELLED never
    // notifies. Transfers are process-bound (viewModelScope), so
    // notifications fire while the process lives.
    private val transferNotifier: TransferNotifier by lazy {
        TransferNotifier(getApplication()) { _state.value.notifyTransfers }
    }

    /** Settings toggle: persisted in the same plain UI prefs as the theme. */
    fun setNotifyTransfers(on: Boolean) {
        _state.update { it.copy(notifyTransfers = on) }
        uiPrefs.edit().putBoolean("notify_transfers", on).apply()
    }

    /** POST_NOTIFICATIONS is asked at most once in context (first
     *  transfer); the Settings toggle may re-ask explicitly. */
    fun notificationsAsked(): Boolean = uiPrefs.getBoolean("notif_asked", false)

    fun markNotificationsAsked() {
        uiPrefs.edit().putBoolean("notif_asked", true).apply()
    }

    fun notificationsPermissionGranted(): Boolean =
        transferNotifier.permissionGranted()

    private fun readThemeMode(): ThemeMode = runCatching {
        ThemeMode.valueOf(uiPrefs.getString("theme_mode", null) ?: ThemeMode.SYSTEM.name)
    }.getOrDefault(ThemeMode.SYSTEM)

    /** Theme override (W7): updates state and persists to plain UI prefs. */
    fun setThemeMode(mode: ThemeMode) {
        _state.update { it.copy(themeMode = mode) }
        uiPrefs.edit().putString("theme_mode", mode.name).apply()
    }

    private fun onNetworkLost() {
        when (_state.value.connection) {
            ConnectionState.CONNECTED, ConnectionState.CHECKING,
            ConnectionState.RECONNECTING, ConnectionState.SERVER_UNAVAILABLE ->
                _state.update {
                    it.copy(connection = ConnectionState.NETWORK_UNAVAILABLE, stale = true)
                }
            else -> Unit
        }
    }

    private fun onNetworkAvailable() {
        when (_state.value.connection) {
            ConnectionState.NETWORK_UNAVAILABLE, ConnectionState.SERVER_UNAVAILABLE,
            ConnectionState.RECONNECTING -> {
                if (_state.value.phase == Phase.Connected) {
                    _state.update { it.copy(connection = ConnectionState.CHECKING) }
                }
                health.kick()
            }
            ConnectionState.CONNECTED -> if (_state.value.stale) health.kick()
            else -> Unit
        }
    }

    /** Manual retry (UI button): cancels any backoff wait and probes now. */
    fun reconnectNow() {
        if (api == null && pendingAttach == null) return
        if (_state.value.connection == ConnectionState.CONNECTED) {
            _state.update { it.copy(connection = ConnectionState.CHECKING) }
        }
        health.kick()
    }

    private fun restoreSession() {
        val saved = tokenStore.load()
        if (saved == null) {
            _state.update { it.copy(phase = Phase.Disconnected) }
            return
        }
        viewModelScope.launch { attach(saved.serverUrl, saved.token, restoring = true) }
    }

    fun connect(url: String, pin: String) {
        viewModelScope.launch {
            _state.update {
                it.copy(
                    phase = Phase.Restoring,
                    connection = ConnectionState.CONNECTING,
                    error = null,
                    notice = null,
                )
            }
            val normalized = try {
                ApiClient.normalizeServerUrl(url)
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        connection = ConnectionState.DISCONNECTED,
                        error = friendly(e),
                    )
                }
                return@launch
            }
            try {
                val bootstrap = ApiClient(normalized)
                val token = withContext(Dispatchers.IO) { bootstrap.authenticate(pin) }
                bootstrap.close()
                tokenStore.save(normalized, token)
                attach(normalized, token)
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        connection = ConnectionState.DISCONNECTED,
                        serverUrl = normalized,
                        error = friendly(e),
                    )
                }
            }
        }
    }

    fun connectOpen(url: String) {
        viewModelScope.launch {
            _state.update {
                it.copy(
                    phase = Phase.Restoring,
                    connection = ConnectionState.CONNECTING,
                    error = null,
                    notice = null,
                )
            }
            val normalized = try {
                ApiClient.normalizeServerUrl(url)
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        connection = ConnectionState.DISCONNECTED,
                        error = friendly(e),
                    )
                }
                return@launch
            }
            attach(normalized, null)
        }
    }

    /**
     * Auto-pairing from a scanned v1 QR code (W1 contract §1 client flow):
     * pre-check the server's `sid` via /api/info (a mismatch aborts before the
     * ticket is ever sent), redeem the ticket at /api/pair, then attach through
     * the existing token path and re-verify the attached server's identity.
     * The ticket is never persisted. Any failure falls back to the Connect
     * screen with the URL pre-filled, the PIN focused, and a specific notice.
     */
    fun connectWithTicket(pair: ScanResult.Pair) {
        viewModelScope.launch {
            _state.update {
                it.copy(
                    phase = Phase.Restoring,
                    connection = ConnectionState.CONNECTING,
                    serverUrl = pair.url,
                    error = null,
                    notice = null,
                )
            }
            val normalized = try {
                ApiClient.normalizeServerUrl(pair.url)
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        connection = ConnectionState.DISCONNECTED,
                        serverUrl = pair.url,
                        error = friendly(e),
                        focusPin = true,
                    )
                }
                return@launch
            }
            val bootstrap = ApiClient(normalized)
            try {
                val info = withContext(Dispatchers.IO) { bootstrap.info() }
                if (info.sid.isNotBlank() && info.sid != pair.sid) {
                    bootstrap.close()
                    pairFallback(normalized, "This QR code belongs to a different server.")
                    return@launch
                }
                val token = withContext(Dispatchers.IO) { bootstrap.pair(pair.ticket, pair.sid) }
                bootstrap.close()
                tokenStore.save(normalized, token)
                attach(normalized, token)
                // Post-auth identity re-check: attach() fetched a fresh info.
                val attached = _state.value
                val attachedInfo = attached.info
                if (attached.phase == Phase.Connected && attachedInfo != null) {
                    val mismatch = (attachedInfo.sid.isNotBlank() && attachedInfo.sid != pair.sid) ||
                        (attachedInfo.instanceId.isNotBlank() &&
                            !attachedInfo.instanceId.startsWith(pair.sid))
                    if (mismatch) {
                        api?.close()
                        api = null
                        tokenStore.clear()
                        pairFallback(normalized, "This QR code belongs to a different server.")
                    }
                }
            } catch (e: Exception) {
                bootstrap.close()
                pairFallback(normalized, friendly(e))
            }
        }
    }

    /** Connect-screen fallback after a failed pairing attempt: URL kept, PIN focused. */
    private fun pairFallback(normalizedUrl: String, message: String) {
        _state.update {
            it.copy(
                phase = Phase.Disconnected,
                connection = ConnectionState.DISCONNECTED,
                serverUrl = normalizedUrl,
                error = null,
                notice = message,
                focusPin = true,
            )
        }
    }

    fun notify(message: String) {
        _state.update { it.copy(notice = message) }
    }

    fun consumePinFocus() {
        _state.update { it.copy(focusPin = false) }
    }

    fun unlock(pin: String) {
        val url = _state.value.serverUrl
        if (url.isBlank()) return
        viewModelScope.launch {
            try {
                val bootstrap = ApiClient(url)
                val token = withContext(Dispatchers.IO) { bootstrap.authenticate(pin) }
                bootstrap.close()
                tokenStore.save(url, token)
                attach(url, token)
                // attach() no longer throws on transport failure (it schedules
                // HealthMonitor retries instead), so only claim success when
                // the attach actually landed.
                if (_state.value.phase == Phase.Connected) {
                    _state.update { it.copy(notice = "Vault unlocked") }
                }
            } catch (e: Exception) {
                _state.update { it.copy(notice = friendly(e)) }
            }
        }
    }

    fun discover() {
        if (_state.value.discovering) return
        viewModelScope.launch {
            _state.update { it.copy(discovering = true, discovered = emptyList(), error = null) }
            val found = runCatching {
                LanDiscovery(getApplication()).discover()
            }.getOrElse { emptyList() }
            _state.update {
                it.copy(
                    discovering = false,
                    discovered = found,
                    error = if (found.isEmpty()) {
                        "No AegisLAN server answered. Enter the address shown in its terminal."
                    } else {
                        null
                    },
                )
            }
        }
    }

    private suspend fun attach(
        url: String,
        token: String?,
        restoring: Boolean = false,
        retry: Boolean = false,
    ) {
        if (!retry) {
            _state.update {
                it.copy(
                    connection = if (restoring) {
                        ConnectionState.RESTORING
                    } else {
                        ConnectionState.CONNECTING
                    },
                )
            }
        }
        probeSeed = url.hashCode().toLong()
        val bootstrap = ApiClient(url, token)
        try {
            val info = withContext(Dispatchers.IO) { bootstrap.info() }
            val effectiveToken = token?.takeIf { info.authenticated }
            if (info.readRequiresAuth && effectiveToken == null) {
                // The server answered and confirmed this session is not
                // authenticated — a confirmed auth state, so clearing the
                // stored token here is allowed (INVARIANT 1 covers transport
                // failures only).
                bootstrap.close()
                tokenStore.clear()
                pendingAttach = null
                health.stop()
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        connection = ConnectionState.AUTH_REQUIRED,
                        serverUrl = url,
                        token = null,
                        stale = false,
                        error = "This vault is locked. Enter the pairing PIN shown on the server.",
                    )
                }
                return
            }
            bootstrap.close()
            api?.close()
            api = ApiClient(url, effectiveToken)
            if (effectiveToken == null && token != null) tokenStore.clear()
            pendingAttach = null
            health.reset()
            if (info.instanceId.isNotBlank()) lastInstanceId = info.instanceId
            _state.update {
                it.copy(
                    phase = Phase.Connected,
                    connection = ConnectionState.CONNECTED,
                    stale = false,
                    serverUrl = url,
                    token = effectiveToken,
                    info = info,
                    path = "/",
                    entries = emptyList(),
                    loading = true,
                    error = null,
                    notice = null,
                    searchQuery = "",
                    searching = false,
                    preview = null,
                )
            }
            loadDirectory("/")
        } catch (e: Exception) {
            if (e is CancellationException) {
                bootstrap.close()
                throw e
            }
            if (health.classify(e) == FailureKind.UNAUTHORIZED) {
                bootstrap.close()
                expireSession()
                return
            }
            // INVARIANT 1 (contract §4): a transport failure NEVER clears the
            // token. The bootstrap client is kept as the probe client, the
            // attach is queued as pending, and the HealthMonitor retries it
            // with backoff until the server answers or auth is confirmed dead.
            api?.close()
            api = bootstrap
            pendingAttach = PendingAttach(url, token)
            _state.update {
                it.copy(
                    phase = Phase.Disconnected,
                    connection = when {
                        !networkAvailable -> ConnectionState.NETWORK_UNAVAILABLE
                        retry -> ConnectionState.RECONNECTING
                        else -> ConnectionState.SERVER_UNAVAILABLE
                    },
                    serverUrl = url,
                    token = token,
                    stale = it.entries.isNotEmpty(),
                    loading = false,
                    error = friendly(e),
                )
            }
            health.schedule()
        }
    }

    fun open(path: String) {
        loadDirectory(path)
    }

    fun up() {
        val path = _state.value.path
        if (path == "/") return
        val parent = path.substringBeforeLast('/').ifBlank { "/" }
        loadDirectory(parent)
    }

    fun goHome() = loadDirectory("/")

    private fun loadDirectory(path: String) {
        val client = api ?: return
        viewModelScope.launch {
            _state.update {
                it.copy(path = path, loading = true, searching = false, searchQuery = "", error = null)
            }
            try {
                val entries = withContext(Dispatchers.IO) { client.list(path) }
                _state.update { it.copy(entries = entries, loading = false) }
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    fun search(query: String) {
        val trimmed = query.trim()
        if (trimmed.isEmpty()) {
            loadDirectory(_state.value.path)
            return
        }
        val client = api ?: return
        viewModelScope.launch {
            _state.update { it.copy(searchQuery = query, searching = true, loading = true) }
            try {
                val results = withContext(Dispatchers.IO) { client.search(trimmed, _state.value.path) }
                _state.update { it.copy(entries = results, loading = false) }
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    fun refresh() {
        val current = _state.value
        if (current.searching && current.searchQuery.isNotBlank()) {
            search(current.searchQuery)
        } else {
            loadDirectory(current.path)
        }
        refreshInfo()
    }

    fun refreshInfo() {
        val client = api ?: return
        viewModelScope.launch {
            try {
                val info = withContext(Dispatchers.IO) { client.info() }
                val restarted = info.instanceId.isNotBlank() &&
                    lastInstanceId != null && info.instanceId != lastInstanceId
                if (restarted && _state.value.connection == ConnectionState.CONNECTED) {
                    // ServerRestarted: let the HealthMonitor probe revalidate
                    // the session and emit the one-shot notice; it owns
                    // lastInstanceId, so don't consume the change here.
                    health.beginCheck()
                } else {
                    if (info.instanceId.isNotBlank()) lastInstanceId = info.instanceId
                    _state.update { it.copy(info = info) }
                }
            } catch (e: Exception) {
                // Failures are no longer swallowed: while connected they enter
                // the state machine (CHECKING -> probe -> backoff).
                if (_state.value.connection == ConnectionState.CONNECTED ||
                    _state.value.connection == ConnectionState.CHECKING
                ) {
                    handleError(e)
                }
            }
        }
    }

    /** Contract §4: mutations are blocked with a reason while not Connected. */
    private fun requireConnectedForMutation(): Boolean {
        if (_state.value.connection == ConnectionState.CONNECTED) return true
        _state.update {
            it.copy(notice = "Not connected — changes are paused until the connection is restored")
        }
        return false
    }

    fun createFolder(name: String) {
        if (!requireConnectedForMutation()) return
        val client = api ?: return
        val parent = _state.value.path
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { client.mkdir(parent, name) }
                _state.update { it.copy(notice = "Folder created") }
                loadDirectory(parent)
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    fun renameEntry(entry: VaultEntry, newName: String) {
        if (!requireConnectedForMutation()) return
        val client = api ?: return
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { client.rename(entry.path, newName) }
                _state.update { it.copy(notice = "Renamed") }
                refreshAfterMutation()
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    fun deleteEntry(entry: VaultEntry) {
        if (!requireConnectedForMutation()) return
        val client = api ?: return
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) { client.delete(entry.path) }
                _state.update { it.copy(notice = "Deleted ${entry.name}") }
                refreshAfterMutation()
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    private fun refreshAfterMutation() {
        val current = _state.value
        if (current.searching && current.searchQuery.isNotBlank()) {
            search(current.searchQuery)
        } else {
            loadDirectory(current.path)
        }
    }

    fun upload(uris: List<Uri>) {
        if (!requireConnectedForMutation()) return
        val client = api ?: return
        if (uris.isEmpty()) return
        val app = getApplication<Application>()
        val directory = _state.value.path
        viewModelScope.launch {
            for (uri in uris) {
                val staged = try {
                    withContext(Dispatchers.IO) { stageUpload(uri) }
                } catch (e: Exception) {
                    _state.update { it.copy(notice = "Could not read the selected file") }
                    transferNotifier.onEvent(
                        TransferEvent(
                            TransferEvent.Kind.UPLOAD,
                            TransferEvent.Outcome.FAILED,
                            "Selected file",
                            reason = "Could not read the selected file",
                        ),
                    )
                    continue
                }
                val id = UUID.randomUUID().toString()
                _state.update {
                    it.copy(uploads = it.uploads + UploadProgress(id, staged.name, 0f))
                }
                try {
                    withContext(Dispatchers.IO) {
                        client.upload(staged.file, directory, staged.name, staged.mime) { progress ->
                            _state.update { current ->
                                current.copy(
                                    uploads = current.uploads.map {
                                        if (it.id == id) it.copy(progress = progress) else it
                                    },
                                )
                            }
                        }
                    }
                    _state.update { current ->
                        current.copy(
                            uploads = current.uploads.map {
                                if (it.id == id) it.copy(progress = 1f, done = true) else it
                            },
                            notice = "${staged.name} uploaded",
                        )
                    }
                    transferNotifier.onEvent(
                        TransferEvent(
                            TransferEvent.Kind.UPLOAD,
                            TransferEvent.Outcome.COMPLETED,
                            staged.name,
                        ),
                    )
                } catch (e: Exception) {
                    _state.update { current ->
                        current.copy(
                            uploads = current.uploads.map {
                                if (it.id == id) it.copy(error = friendly(e)) else it
                            },
                        )
                    }
                    transferNotifier.onEvent(
                        TransferEvent(
                            TransferEvent.Kind.UPLOAD,
                            TransferEvent.Outcome.FAILED,
                            staged.name,
                            reason = friendly(e),
                        ),
                    )
                } finally {
                    staged.file.delete()
                }
            }
            refreshAfterMutation()
            refreshInfo()
        }
    }

    private data class StagedUpload(
        val file: File,
        val name: String,
        val mime: String,
    )

    private fun stageUpload(uri: Uri): StagedUpload {
        val app = getApplication<Application>()
        val resolver = app.contentResolver
        var displayName = "upload-${System.currentTimeMillis()}"
        resolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME),
            null,
            null,
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) {
                val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (index >= 0) displayName = cursor.getString(index) ?: displayName
            }
        }
        val safeName = displayName
            .substringAfterLast('/')
            .replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_")
            .ifBlank { "upload.bin" }
        val file = File(app.cacheDir, "uploads/${UUID.randomUUID()}-$safeName")
        file.parentFile?.mkdirs()
        resolver.openInputStream(uri)?.use { input ->
            file.outputStream().use { output -> input.copyTo(output) }
        } ?: throw IOException("Unable to open the selected file")
        return StagedUpload(
            file = file,
            name = safeName,
            mime = resolver.getType(uri) ?: "application/octet-stream",
        )
    }

    fun preview(entry: VaultEntry) {
        _state.update {
            it.copy(
                preview = PreviewState(
                    entry = entry,
                    loading = entry.kind == "text" || entry.kind == "code",
                ),
            )
        }
        if (entry.kind != "text" && entry.kind != "code") return
        val client = api ?: return
        viewModelScope.launch {
            try {
                val text = withContext(Dispatchers.IO) { client.preview(entry.path) }
                _state.update { current ->
                    val preview = current.preview
                    if (preview?.entry?.path == entry.path) {
                        current.copy(preview = preview.copy(text = text, loading = false))
                    } else {
                        current
                    }
                }
            } catch (e: Exception) {
                _state.update { current ->
                    val preview = current.preview
                    if (preview?.entry?.path == entry.path) {
                        current.copy(preview = preview.copy(text = friendly(e), loading = false))
                    } else {
                        current
                    }
                }
            }
        }
    }

    fun closePreview() {
        _state.update { it.copy(preview = null) }
    }

    // ---- Downloads (W4, contract §3) ----

    fun download(entry: VaultEntry) {
        enqueueDownload(entry)
    }

    /**
     * Starts a persistent download into public `Download/AegisLan` via
     * [DownloadStore]. Returns the new item's id, or null when the request is
     * a no-op (no client, a directory, or the same path already QUEUED/RUNNING).
     */
    private fun enqueueDownload(entry: VaultEntry): Long? {
        val client = api ?: return null
        if (entry.isDir) return null
        val duplicate = _state.value.downloads.any {
            it.entryPath == entry.path &&
                (it.status == DownloadStatus.QUEUED || it.status == DownloadStatus.RUNNING)
        }
        if (duplicate) return null
        val app = getApplication<Application>()
        val id = nextDownloadId++
        downloadEntries[id] = entry
        _state.update {
            it.copy(
                downloads = listOf(
                    DownloadItem(
                        id = id,
                        entryPath = entry.path,
                        name = entry.name,
                        size = entry.size,
                        progress = 0f,
                        status = DownloadStatus.QUEUED,
                    ),
                ) + it.downloads,
            )
        }
        val job = viewModelScope.launch(Dispatchers.IO) {
            val scope = this
            var handle: DownloadStore.Handle? = null
            try {
                updateDownload(id) { it.copy(status = DownloadStatus.RUNNING) }
                // Storage-space pre-check. Approximation: StatFs on the app
                // cache dir's filesystem stands in for the downloads volume —
                // on typical devices both live on the same internal storage
                // partition, but this is not the exact MediaStore volume.
                if (entry.size > 0) {
                    val usable = StatFs(app.cacheDir.path).availableBytes
                    if (entry.size > usable) {
                        updateDownload(id) {
                            it.copy(
                                status = DownloadStatus.FAILED,
                                error = "Not enough storage space",
                            )
                        }
                        transferNotifier.onEvent(
                            TransferEvent(
                                TransferEvent.Kind.DOWNLOAD,
                                TransferEvent.Outcome.FAILED,
                                entry.name,
                                reason = "Not enough storage space",
                            ),
                        )
                        return@launch
                    }
                }
                val displayName = dedupeName(sanitizeDownloadName(entry.name)) {
                    downloadStore.exists(it)
                }
                updateDownload(id) { it.copy(name = displayName) }
                val begun = downloadStore.begin(
                    displayName,
                    entry.mime.ifBlank { "application/octet-stream" },
                )
                handle = begun
                var lastReported: Float? = null
                var reportedIndeterminate = false
                downloadStore.openOutputStream(begun).use { sink ->
                    client.downloadTo(entry.path, sink) { transferred, total ->
                        // downloadTo is blocking with no suspension points, so
                        // cancellation is checked here (fires per buffer read).
                        if (!scope.isActive) throw CancellationException("Download cancelled")
                        if (total != null && total > 0) {
                            val fraction = (transferred.toDouble() / total.toDouble())
                                .toFloat().coerceIn(0f, 1f)
                            // Throttle: only publish when progress moves by
                            // >= 1%, or when it reaches completion.
                            val last = lastReported
                            val shouldReport = when {
                                last == null -> true
                                fraction >= 1f -> last < 1f
                                else -> fraction - last >= 0.01f
                            }
                            if (shouldReport) {
                                lastReported = fraction
                                updateDownload(id) { it.copy(progress = fraction) }
                            }
                        } else if (!reportedIndeterminate) {
                            // Unknown total: publish indeterminate progress once.
                            reportedIndeterminate = true
                            updateDownload(id) { it.copy(progress = null) }
                        }
                    }
                }
                downloadStore.complete(begun)
                handle = null
                val contentUri = downloadStore.uriFor(begun).toString()
                updateDownload(id) {
                    it.copy(
                        status = DownloadStatus.DONE,
                        progress = 1f,
                        contentUri = contentUri,
                        error = null,
                    )
                }
                transferNotifier.onEvent(
                    TransferEvent(
                        TransferEvent.Kind.DOWNLOAD,
                        TransferEvent.Outcome.COMPLETED,
                        displayName,
                        sizeBytes = entry.size,
                    ),
                )
                if (pendingOpenIds.remove(id)) {
                    _state.value.downloads.firstOrNull { it.id == id }?.let(::openDownloaded)
                }
            } catch (e: CancellationException) {
                pendingOpenIds.remove(id)
                handle?.let { runCatching { downloadStore.abandon(it) } }
                updateDownload(id) { it.copy(status = DownloadStatus.CANCELLED, error = null) }
                throw e
            } catch (e: Exception) {
                pendingOpenIds.remove(id)
                handle?.let { runCatching { downloadStore.abandon(it) } }
                updateDownload(id) {
                    it.copy(status = DownloadStatus.FAILED, error = friendly(e))
                }
                transferNotifier.onEvent(
                    TransferEvent(
                        TransferEvent.Kind.DOWNLOAD,
                        TransferEvent.Outcome.FAILED,
                        entry.name,
                        reason = friendly(e),
                    ),
                )
            } finally {
                downloadJobs.remove(id)
            }
        }
        downloadJobs[id] = job
        return id
    }

    private fun updateDownload(id: Long, transform: (DownloadItem) -> DownloadItem) {
        _state.update { current ->
            current.copy(
                downloads = current.downloads.map { if (it.id == id) transform(it) else it },
            )
        }
    }

    fun cancelDownload(id: Long) {
        // The job's CancellationException path marks the item CANCELLED and
        // abandons the partial store entry.
        downloadJobs[id]?.cancel()
    }

    fun retryDownload(id: Long) {
        val item = _state.value.downloads.firstOrNull { it.id == id } ?: return
        if (item.status != DownloadStatus.FAILED && item.status != DownloadStatus.CANCELLED) {
            return
        }
        // Prefer the session's original entry (full mime/kind); fall back to a
        // minimal reconstruction from the fields kept on the item itself.
        val entry = downloadEntries[id] ?: VaultEntry(
            name = item.name,
            path = item.entryPath,
            isDir = false,
            size = item.size,
            modifiedMs = 0L,
            mime = "application/octet-stream",
            kind = "file",
            previewable = false,
        )
        download(entry)
    }

    fun openDownloaded(item: DownloadItem) {
        val uriString = item.contentUri
        if (uriString.isNullOrBlank()) {
            _state.update { it.copy(notice = "This download is not available yet") }
            return
        }
        val app = getApplication<Application>()
        try {
            val uri = Uri.parse(uriString)
            val intent = Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, app.contentResolver.getType(uri) ?: "*/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            app.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            _state.update { it.copy(notice = "No installed app can open this file type") }
        } catch (e: Exception) {
            _state.update { it.copy(notice = friendly(e)) }
        }
    }

    fun shareDownloaded(item: DownloadItem) {
        val uriString = item.contentUri
        if (uriString.isNullOrBlank()) {
            _state.update { it.copy(notice = "This download is not available yet") }
            return
        }
        val app = getApplication<Application>()
        try {
            val uri = Uri.parse(uriString)
            val send = Intent(Intent.ACTION_SEND)
                .setType(app.contentResolver.getType(uri) ?: "*/*")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            val chooser = Intent.createChooser(send, "Share ${item.name}")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            app.startActivity(chooser)
        } catch (_: ActivityNotFoundException) {
            _state.update { it.copy(notice = "No installed app can share this file") }
        } catch (e: Exception) {
            _state.update { it.copy(notice = friendly(e)) }
        }
    }

    /**
     * Open = download-and-open (W4): never touches cacheDir/FileProvider.
     * A DONE download for this path opens immediately; otherwise a persistent
     * download is started (or reused if already in flight) and opened from
     * its success path once it completes.
     */
    fun openExternally(entry: VaultEntry) {
        val done = _state.value.downloads.firstOrNull {
            it.entryPath == entry.path &&
                it.status == DownloadStatus.DONE &&
                !it.contentUri.isNullOrBlank()
        }
        if (done != null) {
            openDownloaded(done)
            return
        }
        val inFlight = _state.value.downloads.firstOrNull {
            it.entryPath == entry.path &&
                (it.status == DownloadStatus.QUEUED || it.status == DownloadStatus.RUNNING)
        }
        if (inFlight != null) {
            pendingOpenIds.add(inFlight.id)
            return
        }
        val id = enqueueDownload(entry) ?: return
        pendingOpenIds.add(id)
    }

    fun loadLogs() {
        val client = api ?: return
        viewModelScope.launch {
            _state.update { it.copy(logsLoading = true) }
            try {
                val logs = withContext(Dispatchers.IO) { client.logs() }
                _state.update { it.copy(logs = logs, logsLoading = false) }
            } catch (e: Exception) {
                handleError(e)
            }
        }
    }

    fun fileUrl(path: String): String? = api?.fileUrl(path)

    /**
     * Shelf folder covers: paths of up to three images inside the folder at
     * [path], for the ledge fan in the vault grid. Read-only UI query over
     * the existing list endpoint; any failure yields an empty list and the
     * UI falls back to the per-kind cover treatment.
     */
    suspend fun folderThumbs(path: String): List<String> {
        val client = api ?: return emptyList()
        return withContext(Dispatchers.IO) {
            runCatching { client.list(path) }.getOrDefault(emptyList())
                .filter { it.kind == "image" }
                .take(3)
                .map { it.path }
        }
    }

    fun logout() {
        val client = api
        health.stop()
        pendingAttach = null
        lastInstanceId = null
        viewModelScope.launch {
            withContext(Dispatchers.IO) { runCatching { client?.logout() } }
            client?.close()
            api = null
            tokenStore.clear()
            // Preserve the theme override across the state reset (W7).
            _state.value = AppUiState(
                phase = Phase.Disconnected,
                themeMode = _state.value.themeMode,
            )
        }
    }

    fun consumeNotice() {
        _state.update { it.copy(notice = null) }
    }

    fun clearFinishedUploads() {
        _state.update { current -> current.copy(uploads = current.uploads.filterNot { it.done }) }
    }

    /** Every request failure routes through the HealthMonitor classifier. */
    private fun handleError(e: Exception) {
        health.onFailure(e)
    }

    /**
     * AUTH_EXPIRED path. Together with attach()'s server-confirmed
     * unauthenticated branch and explicit logout, this is the ONLY place the
     * stored token is cleared — and only because a probe/request actually
     * returned 401 (INVARIANT 1). The old ApiClient is closed and dropped so
     * no dead-token client lingers (the old code kept phase=Connected with a
     * cleared token: the zombie-Connected bug).
     */
    private fun expireSession() {
        health.stop()
        pendingAttach = null
        tokenStore.clear()
        api?.close()
        api = null
        _state.update {
            it.copy(
                phase = Phase.Disconnected,
                connection = ConnectionState.AUTH_EXPIRED,
                token = null,
                stale = false,
                loading = false,
                logsLoading = false,
                info = it.info?.copy(authenticated = false, canWrite = false),
                error = "Session expired — enter the PIN again",
                notice = null,
            )
        }
    }

    /**
     * HealthMonitor (contract §4): the single owner of connectivity state.
     * Private inner logic of the ViewModel — not a separate public class.
     * Every network result is classified before any UI string is produced;
     * ground truth is the GET /api/info probe, with ApiClient.session() wired
     * in as the cheap auth-validity check.
     *
     * Invariants enforced here:
     *  1. The token is cleared ONLY on a confirmed 401 / server-confirmed
     *     unauthenticated response — never on a transport failure.
     *  2. Entries are never blanked on failure: they are kept and flagged
     *     `stale` while probes run.
     */
    private inner class HealthMonitor {
        var attempt: Int = 0
        private var job: Job? = null

        fun classify(e: Throwable): FailureKind = when (e) {
            is ApiException -> classifyHttp(e.statusCode)
            is SocketTimeoutException -> FailureKind.TIMEOUT
            is ConnectException, is UnknownHostException -> FailureKind.UNREACHABLE
            is IOException -> if (networkAvailable) {
                FailureKind.UNREACHABLE
            } else {
                FailureKind.NO_NETWORK
            }
            else -> FailureKind.UNKNOWN
        }

        fun stop() {
            job?.cancel()
            job = null
        }

        fun reset() {
            attempt = 0
            stop()
        }

        /** Cancel any pending backoff and probe/attach again immediately. */
        fun kick() {
            stop()
            attempt = 0
            if (pendingAttach != null) schedule() else beginCheck()
        }

        /** A request failed while (possibly) connected: classify + transition. */
        fun onFailure(e: Exception) {
            if (e is CancellationException) return
            if (classify(e) == FailureKind.UNAUTHORIZED) {
                expireSession()
                return
            }
            when (_state.value.connection) {
                ConnectionState.CONNECTED, ConnectionState.CHECKING,
                ConnectionState.RECONNECTING -> {
                    // INVARIANT 2: entries stay on screen, flagged stale.
                    _state.update {
                        it.copy(
                            connection = ConnectionState.CHECKING,
                            stale = true,
                            loading = false,
                            logsLoading = false,
                            notice = friendly(e),
                        )
                    }
                    beginCheck()
                }
                else -> _state.update {
                    it.copy(loading = false, logsLoading = false, notice = friendly(e))
                }
            }
        }

        /** Immediate probe from a connected-ish state; failure enters the loop. */
        fun beginCheck() {
            if (job?.isActive == true || api == null) return
            job = viewModelScope.launch {
                if (!probe()) runLoop()
            }
        }

        /** Schedule the backoff loop (pending attach retry / periodic probes). */
        fun schedule() {
            if (job?.isActive == true) return
            job = viewModelScope.launch { runLoop() }
        }

        private suspend fun runLoop() {
            while (true) {
                val resting = attempt >= RESTING_AFTER_ATTEMPTS
                delay(
                    if (resting) {
                        RESTING_PROBE_MS
                    } else {
                        backoffDelayMs(attempt, probeSeed)
                    },
                )
                attempt++
                val done = if (pendingAttach != null) {
                    val pending = pendingAttach!!
                    attach(pending.url, pending.token, retry = true)
                    // attach() clears pendingAttach on success and on any
                    // terminal auth outcome; still set means keep retrying.
                    pendingAttach == null
                } else {
                    probe()
                }
                if (done) break
                // Terminal state reached (e.g. expireSession dropped the
                // client): nothing left to probe with.
                if (api == null && pendingAttach == null) break
            }
        }

        /**
         * One ground-truth probe: GET /api/info, plus ApiClient.session() as
         * the auth-validity check. Returns true when CONNECTED was restored.
         */
        suspend fun probe(): Boolean {
            val client = api ?: return false
            val info = try {
                withContext(Dispatchers.IO) { client.info() }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                onProbeFailure(e)
                return false
            }
            val sessionAuth: Boolean? = try {
                withContext(Dispatchers.IO) { client.session() }
                    .optBoolean("authenticated", false)
            } catch (e: ApiException) {
                if (e.statusCode == 401) {
                    expireSession()
                    return false
                }
                null
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                // info() already proved reachability; session() is best-effort.
                null
            }
            onProbeSuccess(info, sessionAuth)
            return _state.value.connection == ConnectionState.CONNECTED
        }

        private fun onProbeFailure(e: Exception) {
            val kind = classify(e)
            if (kind == FailureKind.UNAUTHORIZED) {
                expireSession()
                return
            }
            // Phase is deliberately untouched: a connected vault stays on
            // screen (stale), a disconnected one stays on the Connect screen.
            _state.update {
                it.copy(
                    connection = when {
                        !networkAvailable || kind == FailureKind.NO_NETWORK ->
                            ConnectionState.NETWORK_UNAVAILABLE
                        attempt >= RESTING_AFTER_ATTEMPTS ->
                            ConnectionState.SERVER_UNAVAILABLE
                        else -> ConnectionState.RECONNECTING
                    },
                    stale = true,
                    loading = false,
                )
            }
        }

        private fun onProbeSuccess(info: ServerInfo, sessionAuth: Boolean?) {
            // ServerRestarted is transient: an instance_id change produces a
            // one-shot notice, and the resting state follows revalidation.
            val restarted = info.instanceId.isNotBlank() &&
                lastInstanceId != null && info.instanceId != lastInstanceId
            if (info.instanceId.isNotBlank()) lastInstanceId = info.instanceId
            val heldToken = _state.value.token
            val authenticated = sessionAuth ?: info.authenticated
            if (heldToken != null && !authenticated) {
                if (info.readRequiresAuth) {
                    expireSession()
                    return
                }
                // The server confirmed (HTTP 200) the token is no longer
                // valid, but reads are open: drop the dead token, rebuild the
                // client without it, and continue unauthenticated — exactly
                // attach()'s semantics. Confirmed auth state, not transport.
                tokenStore.clear()
                api?.close()
                api = ApiClient(_state.value.serverUrl, null)
                _state.update { it.copy(token = null) }
            }
            val wasConnected = _state.value.phase == Phase.Connected
            val wasStale = _state.value.stale
            attempt = 0
            _state.update { s ->
                s.copy(
                    phase = Phase.Connected,
                    connection = ConnectionState.CONNECTED,
                    stale = false,
                    info = info,
                    error = null,
                    notice = when {
                        restarted -> "Server restarted — session revalidated"
                        !wasConnected -> "Reconnected"
                        else -> s.notice
                    },
                )
            }
            if (!wasConnected || wasStale || restarted) {
                loadDirectory(_state.value.path)
            }
        }

        // NOTE: plain vals, not a companion object — Kotlin prohibits
        // companion objects inside inner classes.
        /** Attempts 0..5 use the backoff schedule; beyond that the state
         *  rests at SERVER_UNAVAILABLE with periodic 30s probes. */
        private val RESTING_AFTER_ATTEMPTS = 6
        private val RESTING_PROBE_MS = 30_000L
    }

    private fun friendly(e: Throwable): String = when (e) {
        is ApiException -> when (e.code) {
            "BAD_PIN" -> "That PIN is not correct."
            "PAIR_TICKET_INVALID" ->
                "This pairing code has expired or was already used. Enter the PIN to connect."
            "SERVER_MISMATCH" -> "This QR code belongs to a different server."
            "AUTH_UNAVAILABLE" ->
                "The server couldn't create a session. Enter the PIN to connect."
            "RATE_LIMITED" -> "Too many attempts. Wait a minute and try again."
            "BAD_HOST" -> "Use the server's LAN address, not a domain name."
            "CSRF_BLOCKED" -> "The server rejected that request for safety."
            "PATH_TRAVERSAL", "SYMLINK_BLOCKED", "HIDDEN_BLOCKED" ->
                "The server blocked that path for safety."
            else -> e.message
        }
        is UnknownHostException -> "Server not found. Check the address."
        is ConnectException -> "Can't connect. Is AegisLAN running on the same Wi-Fi?"
        is SocketTimeoutException -> "The server took too long to answer."
        is IllegalArgumentException -> e.message ?: "Check the server address."
        else -> e.message ?: "Something went wrong."
    }

    override fun onCleared() {
        api?.close()
        api = null
        super.onCleared()
    }
}
