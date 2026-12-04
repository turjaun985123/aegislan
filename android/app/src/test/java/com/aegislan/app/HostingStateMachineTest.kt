package com.aegislan.app

import com.aegislan.app.hosting.HostStatusParser
import com.aegislan.app.hosting.HostingState
import com.aegislan.app.hosting.HostingStateMachine
import com.aegislan.app.hosting.NativeStatus
import com.aegislan.app.hosting.friendlyStartError
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Hosting state machine (v2.4.0): the transitions the Host screen can
 * take, the native status JSON parser, and the friendly-error
 * mapping. Pure JVM — the Android glue (service, JNI) feeds events
 * through exactly these functions.
 */
class HostingStateMachineTest {

    private val liveStatus = NativeStatus(
        state = "hosting",
        url = "http://192.168.0.105:8080",
        port = 8080,
        pin = "123456",
        rootName = "Vault",
        rootPath = "/storage/emulated/0/Android/data/com.aegislan.app/files/Vault",
    )

    // --- Transitions ---------------------------------------------------

    @Test
    fun startRequestedMovesStoppedToStarting() {
        assertEquals(
            HostingState.Starting,
            HostingStateMachine.onStartRequested(HostingState.Stopped),
        )
        assertEquals(
            HostingState.Starting,
            HostingStateMachine.onStartRequested(HostingState.Error("boom")),
        )
    }

    @Test
    fun startRequestedIsStickyWhileStartingOrHosting() {
        val hosting = HostingStateMachine.onStartSucceeded(liveStatus, "payload")
        assertEquals(hosting, HostingStateMachine.onStartRequested(hosting))
        assertEquals(
            HostingState.Starting,
            HostingStateMachine.onStartRequested(HostingState.Starting),
        )
    }

    @Test
    fun startSucceededCarriesAddressPinAndPayload() {
        val s = HostingStateMachine.onStartSucceeded(liveStatus, "aegislan://pair?v=1")
        val hosting = s as HostingState.Hosting
        assertEquals("http://192.168.0.105:8080", hosting.address)
        assertEquals("123456", hosting.pin)
        assertEquals("Vault", hosting.rootName)
        assertEquals("aegislan://pair?v=1", hosting.pairPayload)
    }

    @Test
    fun stopRequestedAlwaysLandsOnStopped() {
        assertEquals(
            HostingState.Stopped,
            HostingStateMachine.onStopRequested(),
        )
    }

    @Test
    fun statusPollRefreshesPayloadButKeepsTheOldOneWhenNoneIsMinted() {
        val hosting = HostingStateMachine.onStartSucceeded(liveStatus, "old-payload")
        val refreshed = HostingStateMachine.onStatusPolled(hosting, liveStatus, null)
        assertEquals("old-payload", (refreshed as HostingState.Hosting).pairPayload)
        val reminted = HostingStateMachine.onStatusPolled(hosting, liveStatus, "new-payload")
        assertEquals("new-payload", (reminted as HostingState.Hosting).pairPayload)
    }

    @Test
    fun statusPollAdoptsAServerStartedOutsideTheScreen() {
        // Sticky-service restart: the UI thinks it is stopped, the
        // native side is hosting — adopt it.
        val adopted = HostingStateMachine.onStatusPolled(
            HostingState.Stopped,
            liveStatus,
            "payload",
        )
        assertTrue(adopted is HostingState.Hosting)
    }

    @Test
    fun statusPollReportsADeadServerAsAnError() {
        val hosting = HostingStateMachine.onStartSucceeded(liveStatus, null)
        val stopped = liveStatus.copy(state = "stopped")
        val after = HostingStateMachine.onStatusPolled(hosting, stopped, null)
        assertTrue(after is HostingState.Error)
        val errored = liveStatus.copy(state = "error")
        val after2 = HostingStateMachine.onStatusPolled(hosting, errored, null)
        assertTrue(after2 is HostingState.Error)
    }

    @Test
    fun statusPollWithNoStatusChangesNothing() {
        val hosting = HostingStateMachine.onStartSucceeded(liveStatus, null)
        assertEquals(hosting, HostingStateMachine.onStatusPolled(hosting, null, null))
        assertEquals(
            HostingState.Stopped,
            HostingStateMachine.onStatusPolled(HostingState.Stopped, null, null),
        )
    }

    // --- Status JSON parser ----------------------------------------------

    @Test
    fun parserReadsTheRustStatusShape() {
        val json = """{"state":"hosting","url":"http://192.168.0.105:8080","port":8080,""" +
            """"pin":"483920","root_name":"My \"Vault\"","root_path":"/storage/emulated/0/Download","version":"2.4.0"}"""
        val parsed = HostStatusParser.parse(json)
        assertEquals("hosting", parsed?.state)
        assertEquals("http://192.168.0.105:8080", parsed?.url)
        assertEquals(8080, parsed?.port)
        assertEquals("483920", parsed?.pin)
        assertEquals("My \"Vault\"", parsed?.rootName)
        assertEquals("/storage/emulated/0/Download", parsed?.rootPath)
    }

    @Test
    fun parserHandlesTheStoppedSentinel() {
        val parsed = HostStatusParser.parse("""{"state":"stopped"}""")
        assertEquals("stopped", parsed?.state)
    }

    @Test
    fun parserRejectsGarbage() {
        assertNull(HostStatusParser.parse("not json"))
        assertNull(HostStatusParser.parse("""{"url":"http://x"}"""))
        assertNull(HostStatusParser.parse(""))
    }

    // --- Friendly errors ---------------------------------------------------

    @Test
    fun portConflictNamesThePortAndTheRemedy() {
        val msg = friendlyStartError("Unable to bind 0.0.0.0:8080", 8080)
        assertTrue(msg.contains("8080"))
        assertTrue(msg.contains("already in use"))
    }

    @Test
    fun permissionRefusalSteersToTheAppVaultFolder() {
        val msg = friendlyStartError("open root directory: permission denied", 8080)
        assertTrue(msg.contains("app vault folder"))
    }

    @Test
    fun missingFolderSuggestsPickingAgain() {
        val msg = friendlyStartError("Root directory inaccessible: No such file or directory", 8080)
        assertTrue(msg.contains("pick it again"))
    }

    @Test
    fun emptyErrorFallsBackToAGenericSentence() {
        assertTrue(friendlyStartError(null, 8080).isNotBlank())
        assertTrue(friendlyStartError("   ", 8080).isNotBlank())
    }

    @Test
    fun unknownNativeErrorsPassThroughVerbatim() {
        assertEquals("something odd happened", friendlyStartError("something odd happened", 8080))
    }
}
