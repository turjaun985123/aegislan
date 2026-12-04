package com.aegislan.app.hosting

/**
 * Kotlin face of the Rust server's JNI bridge
 * (`server-rs/src/jni_api.rs`, symbols
 * `Java_com_aegislan_app_hosting_NativeServer_*`).
 *
 * The native library is the very same Rust server the desktop binary
 * runs, packaged as `libaegislan_server.so` per ABI by CI. A build
 * without the library (e.g. a local Gradle build that never fetched
 * the CI artifact) must degrade gracefully: [available] is false and
 * every wrapper no-ops or reports "stopped" instead of throwing
 * [UnsatisfiedLinkError] at call time.
 */
object NativeServer {
    private val loadFailure: Throwable? = try {
        System.loadLibrary("aegislan_server")
        null
    } catch (t: Throwable) {
        t
    }

    /** True when the hosting engine is present in this build. */
    val available: Boolean get() = loadFailure == null

    // --- Raw JNI (only call through the safe wrappers below) --------

    /** @return null on success, an error message on failure. */
    external fun nativeStart(rootPath: String, port: Int): String?

    /** Status JSON from the native side; `{"state":"stopped"}` when idle. */
    external fun nativeStatus(): String

    /** A fresh `aegislan://pair?...` payload for the QR code, or null. */
    external fun nativePairPayload(): String?

    external fun nativeStop()

    // --- Safe wrappers ----------------------------------------------

    /** Start hosting [rootPath] on [port]; null on success, else an error string. */
    fun start(rootPath: String, port: Int): String? {
        if (!available) return NOT_INCLUDED_MESSAGE
        return try {
            nativeStart(rootPath, port)
        } catch (t: Throwable) {
            t.message ?: NOT_INCLUDED_MESSAGE
        }
    }

    /** Current native status JSON (never throws). */
    fun statusJson(): String {
        if (!available) return "{\"state\":\"stopped\"}"
        return try {
            nativeStatus()
        } catch (t: Throwable) {
            "{\"state\":\"stopped\"}"
        }
    }

    /** Fresh pairing payload for the QR code, or null when not hosting. */
    fun pairPayload(): String? {
        if (!available) return null
        return try {
            nativePairPayload()
        } catch (t: Throwable) {
            null
        }
    }

    fun stop() {
        if (!available) return
        try {
            nativeStop()
        } catch (t: Throwable) {
            // Nothing sensible to do: the process-global native slot is
            // either stopped or unreachable; the UI state is driven by
            // status polls, which will report "stopped".
        }
    }

    const val NOT_INCLUDED_MESSAGE =
        "The hosting engine is not included in this build of the app."
}
