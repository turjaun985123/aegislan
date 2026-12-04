package com.aegislan.app

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Source-chain guards for the hosting feature (v2.4.0), in the style
 * of ConnectLayoutGuardTest / DarkThemeContrastTest: a JVM test
 * cannot run a foreground service or load a native library, so these
 * assertions pin the wiring that must not silently rot —
 *
 *  1. The manifest declares the service as a dataSync foreground
 *     service plus the permissions its type requires.
 *  2. The service actually starts in the foreground WITH that type
 *     on API 34+ and offers a Stop action.
 *  3. The Kotlin JNI names match the library the CI job builds
 *     (`aegislan_server`), and the Host screen never paints text in
 *     hard-coded black (the dark-mode rule).
 */
class HostingGuardTest {

    private fun sourceFile(relativeFromAppModule: String): File {
        val candidates = listOf(
            File(relativeFromAppModule),
            File("app/$relativeFromAppModule"),
            File("android/app/$relativeFromAppModule"),
        )
        return candidates.firstOrNull { it.isFile }
            ?: throw AssertionError(
                "Guard could not locate $relativeFromAppModule from ${File(".").absolutePath}",
            )
    }

    private fun read(relative: String): String = sourceFile(relative).readText()

    @Test
    fun manifestDeclaresDataSyncHostingService() {
        val manifest = read("src/main/AndroidManifest.xml")
        assertTrue(manifest.contains(".hosting.HostingService"))
        assertTrue(manifest.contains("android:foregroundServiceType=\"dataSync\""))
        assertTrue(manifest.contains("android.permission.FOREGROUND_SERVICE"))
        assertTrue(manifest.contains("android.permission.FOREGROUND_SERVICE_DATA_SYNC"))
        assertTrue(manifest.contains("android.permission.WAKE_LOCK"))
    }

    @Test
    fun manifestDoesNotRequestAllFilesAccess() {
        // MANAGE_EXTERNAL_STORAGE was explicitly NOT shipped with
        // this feature (scoped-storage limits are surfaced in the UI
        // instead). If this assertion ever fails, the change needs
        // the user's explicit say-so, not a quiet manifest edit.
        val manifest = read("src/main/AndroidManifest.xml")
        assertFalse(manifest.contains("MANAGE_EXTERNAL_STORAGE"))
    }

    @Test
    fun serviceStartsForegroundWithDataSyncTypeAndStopAction() {
        val service = read("src/main/java/com/aegislan/app/hosting/HostingService.kt")
        assertTrue(service.contains("FOREGROUND_SERVICE_TYPE_DATA_SYNC"))
        assertTrue(service.contains("ACTION_STOP"))
        assertTrue(service.contains("addAction(0, \"Stop\", stop)"))
        assertTrue(service.contains("Hosting AegisLAN"))
    }

    @Test
    fun nativeBridgeLoadsTheCiBuiltLibraryName() {
        val bridge = read("src/main/java/com/aegislan/app/hosting/NativeServer.kt")
        assertTrue(bridge.contains("System.loadLibrary(\"aegislan_server\")"))
        // The JNI symbol prefix depends on these exact declarations.
        assertTrue(bridge.contains("external fun nativeStart"))
        assertTrue(bridge.contains("external fun nativeStatus"))
        assertTrue(bridge.contains("external fun nativePairPayload"))
        assertTrue(bridge.contains("external fun nativeStop"))
    }

    @Test
    fun hostScreenNeverPaintsHardCodedBlackText() {
        val screen = read("src/main/java/com/aegislan/app/ui/screens/HostScreen.kt")
        assertFalse(screen.contains("Color.Black"))
        assertFalse(screen.contains("color = Color("))
        // Status must be wording: the hosting state line is plain text.
        assertTrue(screen.contains("HOSTING NOW"))
    }
}
