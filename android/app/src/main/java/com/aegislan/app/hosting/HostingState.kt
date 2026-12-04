package com.aegislan.app.hosting

/**
 * Pure-Kotlin hosting state layer (v2.4.0): the UI state model, the
 * parser for the native status JSON, the friendly-error mapping and
 * the transition rules. No Android imports — the whole file is driven
 * by `HostingStateMachineTest` on the JVM. [HostingManager] owns the
 * live StateFlow and feeds it through these transitions.
 */

/** What the Host screen shows. Status is wording, never colour. */
sealed interface HostingState {
    data object Stopped : HostingState
    data object Starting : HostingState
    data class Hosting(
        val address: String,
        val pin: String,
        val rootName: String,
        val rootPath: String,
        /** `aegislan://pair?...` for the QR code; refreshed every 240 s. */
        val pairPayload: String?,
    ) : HostingState

    /** A start failure or a server that died on its own. [message] is UI-ready. */
    data class Error(val message: String) : HostingState
}

/** Parsed form of the status JSON produced by `server-rs/src/host.rs`. */
data class NativeStatus(
    val state: String,
    val url: String,
    val port: Int,
    val pin: String,
    val rootName: String,
    val rootPath: String,
)

/**
 * Minimal extractor for the flat status object. The Rust side emits
 * exactly one shape (`{"state":...,"url":...,"port":N,...}` with
 * JSON-escaped strings), so a small strict parser beats pulling a
 * framework JSON dependency into the unit-test classpath.
 */
object HostStatusParser {
    fun parse(json: String): NativeStatus? {
        val state = extractString(json, "state") ?: return null
        if (state == "stopped") {
            return NativeStatus("stopped", "", 0, "", "", "")
        }
        val url = extractString(json, "url") ?: return null
        val port = extractInt(json, "port") ?: return null
        val pin = extractString(json, "pin") ?: return null
        val rootName = extractString(json, "root_name") ?: return null
        val rootPath = extractString(json, "root_path") ?: return null
        return NativeStatus(state, url, port, pin, rootName, rootPath)
    }

    private fun extractString(json: String, key: String): String? {
        val match = Regex("\"$key\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\"").find(json) ?: return null
        return unescape(match.groupValues[1])
    }

    private fun extractInt(json: String, key: String): Int? {
        val match = Regex("\"$key\"\\s*:\\s*(\\d+)").find(json) ?: return null
        return match.groupValues[1].toIntOrNull()
    }

    private fun unescape(raw: String): String {
        if (!raw.contains('\\')) return raw
        val out = StringBuilder(raw.length)
        var i = 0
        while (i < raw.length) {
            val c = raw[i]
            if (c != '\\' || i + 1 >= raw.length) {
                out.append(c)
                i++
                continue
            }
            when (raw[i + 1]) {
                '"' -> { out.append('"'); i += 2 }
                '\\' -> { out.append('\\'); i += 2 }
                '/' -> { out.append('/'); i += 2 }
                'n' -> { out.append('\n'); i += 2 }
                'r' -> { out.append('\r'); i += 2 }
                't' -> { out.append('\t'); i += 2 }
                'u' -> {
                    val hex = raw.substring(i + 2, minOf(i + 6, raw.length))
                    val code = hex.toIntOrNull(16)
                    if (code != null && hex.length == 4) {
                        out.append(code.toChar())
                        i += 6
                    } else {
                        out.append('u')
                        i += 2
                    }
                }
                else -> { out.append(raw[i + 1]); i += 2 }
            }
        }
        return out.toString()
    }
}

/**
 * Map a native start error to the sentence the Host screen shows.
 * The Rust errors are already human-readable; the mapping exists for
 * the failures a phone user can actually act on (port busy, folder
 * refused), which must name the remedy, not the errno.
 */
fun friendlyStartError(raw: String?, port: Int): String {
    val text = raw?.trim().orEmpty()
    val lower = text.lowercase()
    return when {
        text.isEmpty() -> "The server could not be started. Please try again."
        "already hosting" in lower ->
            "Hosting is already running."
        "unable to bind" in lower || "address already in use" in lower || "addrinuse" in lower ->
            "Port $port is already in use — another server or app is using it. " +
                "Stop it, then try again."
        "permission denied" in lower || "permission" in lower && "denied" in lower ->
            "Android refused access to that folder, so the server cannot host it. " +
                "Grant hosting storage access on the Host screen, or use the " +
                "app vault folder — it always works."
        "not a directory" in lower || "expected directory" in lower ->
            "That location is not a folder the server can host."
        "inaccessible" in lower || "not found" in lower ->
            "That folder could not be opened. It may have been moved or deleted — pick it again."
        "csprng" in lower ->
            "Secure random numbers are unavailable on this device, so the server refused to start."
        "not included in this build" in lower -> text
        else -> text
    }
}

/** What tapping Start should do about the all-files-access gate (v2.4.1). */
enum class HostingAccessAction {
    /** Start hosting with the selected folder. */
    PROCEED,

    /** Show the explanation card — the one ask allowed this Host visit. */
    SHOW_EXPLANATION,

    /** Already explained once this visit: fall back to the app vault folder. */
    USE_APP_VAULT,
}

/** What returning from the system all-files-access settings page should do (v2.4.1). */
enum class HostingAccessReturn {
    /** Access granted and a start was waiting on it: start now. */
    START_NOW,

    /** Access granted, nothing pending: just close the explanation card. */
    DISMISS_CARD,

    /** Declined with a start pending: host the app vault folder instead. */
    FALL_BACK_AND_START,

    /** Declined, nothing pending: select the app vault folder, with the note. */
    FALL_BACK_ONLY,

    /** Not an ask flow (came from the persistent row): only refresh the status. */
    NONE,
}

/**
 * The all-files-access gate for hosting (v2.4.1, the user's explicit
 * decision of 2026-12-04). Since Android 11 the in-process server can
 * open a user-picked shared folder by path only when the user has
 * granted the app all-files access (`MANAGE_EXTERNAL_STORAGE`,
 * `Environment.isExternalStorageManager()`). The gate is asked in
 * context — when a shared folder is picked or Start is tapped with
 * one selected — and at most once per Host visit: after one
 * explanation, a further Start (or a declined settings trip) falls
 * back to the app vault folder instead of nagging. Pure decisions —
 * the Host screen feeds it the live SDK level and grant state and
 * acts on the result; `HostingStateMachineTest` pins every branch.
 */
object HostingAccessFlow {
    /** All-files access exists as a gate from Android 11 (API 30). */
    const val MIN_SDK = 30

    /** True when the selected folder is subject to the gate at [sdkInt]. */
    fun gateApplies(sdkInt: Int, isAppVault: Boolean): Boolean =
        sdkInt >= MIN_SDK && !isAppVault

    /** A folder pick should raise the explanation card when the gate applies and access is missing. */
    fun shouldPromptOnPick(sdkInt: Int, granted: Boolean, isAppVault: Boolean): Boolean =
        gateApplies(sdkInt, isAppVault) && !granted

    fun onStartTapped(
        sdkInt: Int,
        granted: Boolean,
        isAppVault: Boolean,
        askedThisVisit: Boolean,
    ): HostingAccessAction = when {
        !gateApplies(sdkInt, isAppVault) || granted -> HostingAccessAction.PROCEED
        askedThisVisit -> HostingAccessAction.USE_APP_VAULT
        else -> HostingAccessAction.SHOW_EXPLANATION
    }

    fun onReturnedFromSettings(
        granted: Boolean,
        askInFlight: Boolean,
        startWasPending: Boolean,
    ): HostingAccessReturn = when {
        granted && startWasPending -> HostingAccessReturn.START_NOW
        granted -> HostingAccessReturn.DISMISS_CARD
        !askInFlight -> HostingAccessReturn.NONE
        startWasPending -> HostingAccessReturn.FALL_BACK_AND_START
        else -> HostingAccessReturn.FALL_BACK_ONLY
    }
}

/** Transition rules for [HostingState]. Every move the UI can make goes through here. */
object HostingStateMachine {
    fun onStartRequested(current: HostingState): HostingState = when (current) {
        is HostingState.Hosting, HostingState.Starting -> current
        else -> HostingState.Starting
    }

    fun onStartSucceeded(
        status: NativeStatus,
        pairPayload: String?,
    ): HostingState = HostingState.Hosting(
        address = status.url,
        pin = status.pin,
        rootName = status.rootName,
        rootPath = status.rootPath,
        pairPayload = pairPayload,
    )

    fun onStartFailed(rawError: String?, port: Int): HostingState =
        HostingState.Error(friendlyStartError(rawError, port))

    fun onStopRequested(): HostingState = HostingState.Stopped

    /** A status poll landed: fold it into the current state. */
    fun onStatusPolled(
        current: HostingState,
        status: NativeStatus?,
        freshPairPayload: String?,
    ): HostingState {
        if (status == null) return current
        return when (status.state) {
            "hosting" -> when (current) {
                is HostingState.Hosting -> current.copy(
                    address = status.url,
                    pin = status.pin,
                    rootName = status.rootName,
                    rootPath = status.rootPath,
                    pairPayload = freshPairPayload ?: current.pairPayload,
                )
                // The service (re)started outside this screen's flow —
                // e.g. a sticky-service restart. Adopt the live server.
                else -> onStartSucceeded(status, freshPairPayload)
            }
            "error" -> when (current) {
                is HostingState.Hosting ->
                    HostingState.Error("The hosted server stopped unexpectedly.")
                else -> current
            }
            // "stopped": the native side has nothing running. If the UI
            // still believes it is hosting, the server is gone.
            else -> when (current) {
                is HostingState.Hosting ->
                    HostingState.Error("The hosted server stopped unexpectedly.")
                else -> current
            }
        }
    }
}
