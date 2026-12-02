package com.aegislan.app

import com.aegislan.app.data.FailureKind
import com.aegislan.app.data.backoffDelayMs
import com.aegislan.app.data.classifyHttp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * JVM unit tests for the connectivity state machine helpers (W5 contract):
 * HTTP failure classification and the deterministic capped backoff schedule.
 * Backoff base schedule is 1000, 2000, 4000, 8000, 15000, then capped at
 * 30000, plus deterministic jitter in [0, 250) derived from the seed.
 */
class ConnectivityTest {

    // --- classifyHttp ---

    @Test
    fun classify401IsUnauthorized() {
        assertEquals(FailureKind.UNAUTHORIZED, classifyHttp(401))
    }

    @Test
    fun classify500IsServerError() {
        assertEquals(FailureKind.SERVER_ERROR, classifyHttp(500))
    }

    @Test
    fun classify503IsServerError() {
        assertEquals(FailureKind.SERVER_ERROR, classifyHttp(503))
    }

    @Test
    fun classify404IsUnknown() {
        assertEquals(FailureKind.UNKNOWN, classifyHttp(404))
    }

    @Test
    fun classify200IsUnknown() {
        // A success code is not a failure; classifyHttp maps it to UNKNOWN.
        assertEquals(FailureKind.UNKNOWN, classifyHttp(200))
    }

    // --- backoffDelayMs ---

    private fun assertBackoffInRange(attempt: Int, seed: Long, base: Long) {
        val delay = backoffDelayMs(attempt, seed)
        assertTrue(
            "attempt $attempt seed $seed: delay $delay not in [$base, ${base + 250})",
            delay >= base && delay < base + 250,
        )
    }

    @Test
    fun backoffAttempt0() {
        assertBackoffInRange(attempt = 0, seed = 42L, base = 1000L)
    }

    @Test
    fun backoffAttempt1() {
        assertBackoffInRange(attempt = 1, seed = 42L, base = 2000L)
    }

    @Test
    fun backoffAttempt2() {
        assertBackoffInRange(attempt = 2, seed = 42L, base = 4000L)
    }

    @Test
    fun backoffAttempt3() {
        assertBackoffInRange(attempt = 3, seed = 42L, base = 8000L)
    }

    @Test
    fun backoffAttempt4() {
        assertBackoffInRange(attempt = 4, seed = 42L, base = 15000L)
    }

    @Test
    fun backoffAttempt5IsCapped() {
        assertBackoffInRange(attempt = 5, seed = 42L, base = 30000L)
    }

    @Test
    fun backoffAttempt10IsCapped() {
        assertBackoffInRange(attempt = 10, seed = 42L, base = 30000L)
    }

    @Test
    fun backoffIsDeterministicForSameSeedAndAttempt() {
        for (attempt in 0..10) {
            assertEquals(
                "attempt $attempt must be deterministic for a fixed seed",
                backoffDelayMs(attempt, 1234L),
                backoffDelayMs(attempt, 1234L),
            )
        }
    }

    @Test
    fun backoffDifferentSeedsStayInRange() {
        // Different seeds may produce different jitter; only the range is
        // contractual, never inequality between seeds.
        for (seed in listOf(0L, 1L, 7L, 99L, 123456789L, -1L)) {
            assertBackoffInRange(attempt = 0, seed = seed, base = 1000L)
            assertBackoffInRange(attempt = 3, seed = seed, base = 8000L)
            assertBackoffInRange(attempt = 9, seed = seed, base = 30000L)
        }
    }
}
