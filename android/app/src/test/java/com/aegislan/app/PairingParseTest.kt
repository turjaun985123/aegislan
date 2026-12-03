package com.aegislan.app

import com.aegislan.app.data.ScanResult
import com.aegislan.app.data.parseScan
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * JVM unit tests for the QR pairing parser (pairing protocol v1, W1 contract §1).
 * The ticket below is a 22-char base64url-shaped stand-in, never a real ticket.
 */
class PairingParseTest {

    private val ticket = "ABCDEFGHIJKLMNOPQRSTUV" // 22 chars
    private val encodedUrl = "http%3A%2F%2F192.168.1.20%3A8080"
    private val plainUrl = "http://192.168.1.20:8080"

    @Test
    fun canonicalV1PayloadParses() {
        val raw = "aegislan://pair?v=1&url=$encodedUrl&t=$ticket&sid=0123abcd&n=Home%20Server"
        assertEquals(
            ScanResult.Pair(
                url = plainUrl,
                ticket = ticket,
                sid = "0123abcd",
                name = "Home Server",
            ),
            parseScan(raw),
        )
    }

    @Test
    fun pairPayloadUsesUrlNotDisplayName() {
        // v2.2.2 field case: the server's hostname is literally "localhost"
        // while its primary URL is a LAN IP. The display name must never be
        // mistaken for the address; the sid travels untouched for the
        // wrong-server pre-check.
        val raw = "aegislan://pair?v=1&url=http%3A%2F%2F192.168.0.101%3A8080" +
            "&t=$ticket&sid=89abcdef&n=localhost"
        assertEquals(
            ScanResult.Pair(
                url = "http://192.168.0.101:8080",
                ticket = ticket,
                sid = "89abcdef",
                name = "localhost",
            ),
            parseScan(raw),
        )
    }

    @Test
    fun percentEncodedUrlDecodes() {
        val raw = "aegislan://pair?v=1&url=https%3A%2F%2Fexample.local%3A8443%2F" +
            "&t=$ticket&sid=deadbeef"
        assertEquals(
            ScanResult.Pair(
                url = "https://example.local:8443",
                ticket = ticket,
                sid = "deadbeef",
                name = null,
            ),
            parseScan(raw),
        )
    }

    @Test
    fun legacyBareUrl() {
        assertEquals(ScanResult.Legacy(plainUrl), parseScan(plainUrl))
        assertEquals(ScanResult.Legacy(plainUrl), parseScan("  $plainUrl/  "))
    }

    @Test
    fun legacyIpv6Url() {
        assertEquals(
            ScanResult.Legacy("http://[fd00::1]:8080"),
            parseScan("http://[fd00::1]:8080"),
        )
    }

    @Test
    fun legacyUrlParamForm() {
        // Non-http wrapper payload: the url= parameter carries the server URL
        // (an http(s)-prefixed payload is itself the URL, per the original
        // extractServerUrl branch order).
        val raw = "aegislan://connect?url=$plainUrl&other=1"
        assertEquals(ScanResult.Legacy(plainUrl), parseScan(raw))
    }

    @Test
    fun missingTicketFallsBackToLegacy() {
        val raw = "aegislan://pair?v=1&url=$encodedUrl&sid=0123abcd"
        assertEquals(ScanResult.Legacy(plainUrl), parseScan(raw))
    }

    @Test
    fun unsupportedVersion() {
        val raw = "aegislan://pair?v=2&url=$encodedUrl&t=$ticket&sid=0123abcd"
        assertEquals(ScanResult.Unsupported(2), parseScan(raw))
    }

    @Test
    fun missingVersionIsInvalid() {
        val raw = "aegislan://pair?url=$encodedUrl&t=$ticket&sid=0123abcd"
        assertEquals(ScanResult.Invalid, parseScan(raw))
    }

    @Test
    fun duplicateParamIsInvalid() {
        val raw = "aegislan://pair?v=1&v=1&url=$encodedUrl&t=$ticket&sid=0123abcd"
        assertEquals(ScanResult.Invalid, parseScan(raw))
    }

    @Test
    fun garbageIsInvalid() {
        assertEquals(ScanResult.Invalid, parseScan("not a qr payload at all"))
        assertEquals(ScanResult.Invalid, parseScan(""))
        assertEquals(ScanResult.Invalid, parseScan("ftp://192.168.1.20:8080"))
    }

    @Test
    fun legacyUrlWithCredentialsIsRejected() {
        assertEquals(ScanResult.Invalid, parseScan("http://user:pass@192.168.1.20:8080"))
    }

    @Test
    fun pairUrlWithCredentialsIsInvalid() {
        val credUrl = "http%3A%2F%2Fuser%3Apass%40192.168.1.20%3A8080"
        val raw = "aegislan://pair?v=1&url=$credUrl&t=$ticket&sid=0123abcd"
        assertEquals(ScanResult.Invalid, parseScan(raw))
    }

    @Test
    fun malformedPercentEncodingIsInvalid() {
        val raw = "aegislan://pair?v=1&url=http%3A%2F%2F192.168.1.20%3A8080%zz" +
            "&t=$ticket&sid=0123abcd"
        assertEquals(ScanResult.Invalid, parseScan(raw))
    }
}
