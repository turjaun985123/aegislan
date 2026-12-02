package com.aegislan.app

import android.app.Application
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.aegislan.app.data.ApiClient
import com.aegislan.app.data.ApiException
import com.aegislan.app.data.LanDiscovery
import com.aegislan.app.data.SavedSession
import com.aegislan.app.data.ScanResult
import com.aegislan.app.data.TokenStore
import com.aegislan.app.data.VaultEntry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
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
    private val _state = MutableStateFlow(AppUiState())
    val state: StateFlow<AppUiState> = _state.asStateFlow()

    private var api: ApiClient? = null

    init {
        restoreSession()
    }

    private fun restoreSession() {
        val saved = tokenStore.load()
        if (saved == null) {
            _state.update { it.copy(phase = Phase.Disconnected) }
            return
        }
        viewModelScope.launch { attach(saved.serverUrl, saved.token) }
    }

    fun connect(url: String, pin: String) {
        viewModelScope.launch {
            _state.update { it.copy(phase = Phase.Restoring, error = null, notice = null) }
            val normalized = try {
                ApiClient.normalizeServerUrl(url)
            } catch (e: Exception) {
                _state.update { it.copy(phase = Phase.Disconnected, error = friendly(e)) }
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
                    it.copy(phase = Phase.Disconnected, serverUrl = normalized, error = friendly(e))
                }
            }
        }
    }

    fun connectOpen(url: String) {
        viewModelScope.launch {
            _state.update { it.copy(phase = Phase.Restoring, error = null, notice = null) }
            val normalized = try {
                ApiClient.normalizeServerUrl(url)
            } catch (e: Exception) {
                _state.update { it.copy(phase = Phase.Disconnected, error = friendly(e)) }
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
                it.copy(phase = Phase.Restoring, serverUrl = pair.url, error = null, notice = null)
            }
            val normalized = try {
                ApiClient.normalizeServerUrl(pair.url)
            } catch (e: Exception) {
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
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
                _state.update { it.copy(notice = "Vault unlocked") }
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

    private suspend fun attach(url: String, token: String?) {
        val bootstrap = ApiClient(url, token)
        try {
            val info = withContext(Dispatchers.IO) { bootstrap.info() }
            val effectiveToken = token?.takeIf { info.authenticated }
            if (info.readRequiresAuth && effectiveToken == null) {
                bootstrap.close()
                tokenStore.clear()
                _state.update {
                    it.copy(
                        phase = Phase.Disconnected,
                        serverUrl = url,
                        error = "This vault is locked. Enter the pairing PIN shown on the server.",
                    )
                }
                return
            }
            bootstrap.close()
            api?.close()
            api = ApiClient(url, effectiveToken)
            if (effectiveToken == null && token != null) tokenStore.clear()
            _state.update {
                it.copy(
                    phase = Phase.Connected,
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
            bootstrap.close()
            if (token != null) tokenStore.clear()
            _state.update { it.copy(phase = Phase.Disconnected, serverUrl = url, error = friendly(e)) }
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
            runCatching { withContext(Dispatchers.IO) { client.info() } }
                .onSuccess { info -> _state.update { it.copy(info = info) } }
        }
    }

    fun createFolder(name: String) {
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
                } catch (e: Exception) {
                    _state.update { current ->
                        current.copy(
                            uploads = current.uploads.map {
                                if (it.id == id) it.copy(error = friendly(e)) else it
                            },
                        )
                    }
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

    fun openExternally(entry: VaultEntry) {
        val client = api ?: return
        val app = getApplication<Application>()
        viewModelScope.launch {
            try {
                val safeName = entry.name.substringAfterLast('/').ifBlank { "download" }
                val target = File(app.cacheDir, "downloads/$safeName")
                withContext(Dispatchers.IO) { client.download(entry.path, target) }
                val uri = FileProvider.getUriForFile(app, "${app.packageName}.files", target)
                val intent = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, entry.mime.ifBlank { "*/*" })
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                app.startActivity(intent)
            } catch (_: ActivityNotFoundException) {
                _state.update { it.copy(notice = "No installed app can open this file type") }
            } catch (e: Exception) {
                handleError(e)
            }
        }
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

    fun logout() {
        val client = api
        viewModelScope.launch {
            withContext(Dispatchers.IO) { runCatching { client?.logout() } }
            client?.close()
            api = null
            tokenStore.clear()
            _state.value = AppUiState(phase = Phase.Disconnected)
        }
    }

    fun consumeNotice() {
        _state.update { it.copy(notice = null) }
    }

    fun clearFinishedUploads() {
        _state.update { current -> current.copy(uploads = current.uploads.filterNot { it.done }) }
    }

    private fun handleError(e: Exception) {
        val message = friendly(e)
        if (e is ApiException && e.statusCode == 401) {
            tokenStore.clear()
            _state.update {
                it.copy(
                    token = null,
                    info = it.info?.copy(authenticated = false, canWrite = false),
                    loading = false,
                    logsLoading = false,
                    notice = "Session expired. Unlock again to continue.",
                )
            }
        } else {
            _state.update { it.copy(loading = false, logsLoading = false, notice = message) }
        }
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
