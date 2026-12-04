package com.aegislan.app.hosting

import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/**
 * UI-facing owner of hosting (v2.4.0): holds the [HostingState] flow
 * the Host screen renders, persists the chosen folder, and talks to
 * [HostingService], which owns the native server's lifetime. The
 * service reports back through [onNativeStarted] / [onNativeFailed] /
 * [onNativeStopped]; the screen additionally polls [refreshFromNative]
 * so a server that died on its own is noticed.
 *
 * Plain SharedPreferences — the folder path is not a secret (the PIN
 * never leaves the native side; it is read from status, not stored).
 */
object HostingManager {
    const val HOST_PORT = 8080

    private const val PREFS = "aegislan.hosting"
    private const val KEY_FOLDER_PATH = "folder_path"
    private const val KEY_FOLDER_NAME = "folder_name"
    private const val KEY_FOLDER_IS_APP_VAULT = "folder_is_app_vault"
    private const val KEY_WAS_HOSTING = "was_hosting"

    private val _state = MutableStateFlow<HostingState>(HostingState.Stopped)
    val state: StateFlow<HostingState> = _state.asStateFlow()

    private val _folder = MutableStateFlow<HostFolderChoice?>(null)
    val folder: StateFlow<HostFolderChoice?> = _folder.asStateFlow()

    @Volatile
    private var initialised = false

    /** Load persisted choices and adopt any already-running native server. Idempotent. */
    fun init(context: Context) {
        if (initialised) return
        initialised = true
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val savedPath = prefs.getString(KEY_FOLDER_PATH, null)
        _folder.value = if (savedPath != null) {
            HostFolderChoice(
                displayName = prefs.getString(KEY_FOLDER_NAME, null) ?: "Picked folder",
                path = savedPath,
                isAppVault = prefs.getBoolean(KEY_FOLDER_IS_APP_VAULT, false),
            )
        } else {
            HostFolderChoice.appVault(appVaultPath(context))
        }
        refreshFromNative(fetchPayload = true)
    }

    /** The app-managed vault folder: always openable by the native server. */
    fun appVaultPath(context: Context): String {
        val base = context.getExternalFilesDir(null) ?: context.filesDir
        val dir = File(base, "Vault")
        if (!dir.exists()) dir.mkdirs()
        return dir.absolutePath
    }

    fun setFolder(context: Context, choice: HostFolderChoice) {
        _folder.value = choice
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString(KEY_FOLDER_PATH, choice.path)
            .putString(KEY_FOLDER_NAME, choice.displayName)
            .putBoolean(KEY_FOLDER_IS_APP_VAULT, choice.isAppVault)
            .apply()
    }

    /** The path the service should host (falls back to the app vault folder). */
    fun folderPath(context: Context): String {
        init(context)
        return _folder.value?.path ?: appVaultPath(context)
    }

    fun start(context: Context) {
        init(context)
        if (!NativeServer.available) {
            _state.value = HostingState.Error(NativeServer.NOT_INCLUDED_MESSAGE)
            return
        }
        _state.value = HostingStateMachine.onStartRequested(_state.value)
        if (_state.value is HostingState.Starting) {
            ContextCompat.startForegroundService(
                context,
                Intent(context, HostingService::class.java).setAction(HostingService.ACTION_START),
            )
        }
    }

    fun stop(context: Context) {
        _state.value = HostingStateMachine.onStopRequested()
        // The service performs the native stop and confirms via
        // onNativeStopped; startService (not stopService) so the
        // ACTION_STOP intent is delivered to a running service.
        try {
            context.startService(
                Intent(context, HostingService::class.java).setAction(HostingService.ACTION_STOP),
            )
        } catch (t: Throwable) {
            // Service not running — make sure the native side agrees.
            NativeServer.stop()
            onNativeStopped(context)
        }
    }

    /** True when a previous session ended while hosting (sticky-restart resume). */
    fun wasHosting(context: Context): Boolean =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getBoolean(KEY_WAS_HOSTING, false)

    private fun setWasHosting(context: Context, value: Boolean) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putBoolean(KEY_WAS_HOSTING, value)
            .apply()
    }

    // --- Service callbacks -------------------------------------------

    fun onNativeStarted(context: Context) {
        setWasHosting(context, true)
        val status = HostStatusParser.parse(NativeServer.statusJson())
        if (status != null && status.state == "hosting") {
            _state.value = HostingStateMachine.onStartSucceeded(
                status,
                NativeServer.pairPayload(),
            )
        } else {
            _state.value = HostingState.Error("The server did not come up. Please try again.")
        }
    }

    fun onNativeFailed(context: Context, rawError: String?) {
        setWasHosting(context, false)
        _state.value = HostingStateMachine.onStartFailed(rawError, HOST_PORT)
    }

    fun onNativeStopped(context: Context) {
        setWasHosting(context, false)
        if (_state.value !is HostingState.Error) {
            _state.value = HostingState.Stopped
        }
    }

    // --- Polling (driven by the Host screen while it is visible) -----

    /** Fold the native status into the UI state; detects a server that died alone. */
    fun refreshFromNative(fetchPayload: Boolean = false) {
        val status = HostStatusParser.parse(NativeServer.statusJson())
        val payload = if (fetchPayload && status?.state == "hosting") {
            NativeServer.pairPayload()
        } else {
            null
        }
        _state.value = HostingStateMachine.onStatusPolled(_state.value, status, payload)
    }

    /** Mint a fresh pairing payload for the QR (the old ticket ages out at 300 s). */
    fun refreshPairPayload() {
        val current = _state.value
        if (current is HostingState.Hosting) {
            val payload = NativeServer.pairPayload()
            if (payload != null) {
                _state.value = current.copy(pairPayload = payload)
            }
        }
    }
}
