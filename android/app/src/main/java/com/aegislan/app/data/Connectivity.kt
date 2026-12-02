package com.aegislan.app.data

/**
 * Pure connectivity primitives (W1 contract §4). No Android imports, no I/O,
 * no randomness: everything here is deterministic and unit-testable.
 *
 * The ViewModel's HealthMonitor classifies every network result through
 * [FailureKind] / [classifyHttp] before any UI string is produced, drives the
 * resting state through [ConnectionState], and schedules reconnect probes
 * with [backoffDelayMs].
 */

enum class FailureKind { UNAUTHORIZED, SERVER_ERROR, TIMEOUT, UNREACHABLE, NO_NETWORK, UNKNOWN }

/**
 * Resting connectivity states. `ServerRestarted` from the contract is NOT a
 * resting state: it is a transient one-shot notice emitted when a probe sees
 * the server's `instance_id` change (see AegisViewModel's HealthMonitor).
 */
enum class ConnectionState {
    DISCONNECTED,
    CONNECTING,
    RESTORING,
    CONNECTED,
    CHECKING,
    RECONNECTING,
    SERVER_UNAVAILABLE,
    NETWORK_UNAVAILABLE,
    AUTH_EXPIRED,
    AUTH_REQUIRED,
}

/** 401 -> UNAUTHORIZED, 5xx -> SERVER_ERROR, anything else -> UNKNOWN. */
fun classifyHttp(code: Int): FailureKind = when {
    code == 401 -> FailureKind.UNAUTHORIZED
    code in 500..599 -> FailureKind.SERVER_ERROR
    else -> FailureKind.UNKNOWN
}

private val BACKOFF_SCHEDULE_MS = longArrayOf(1_000L, 2_000L, 4_000L, 8_000L, 15_000L, 30_000L)

/**
 * Backoff for reconnect probe [attempt] (0-based): 1s, 2s, 4s, 8s, 15s, then
 * capped at 30s, plus a deterministic jitter in [0, 250ms) derived from
 * [jitterSeed] and [attempt] via a SplitMix64 finalizer. Pure: the same
 * (attempt, jitterSeed) pair always yields the same delay.
 */
fun backoffDelayMs(attempt: Int, jitterSeed: Long): Long {
    val index = attempt.coerceIn(0, BACKOFF_SCHEDULE_MS.lastIndex)
    val base = BACKOFF_SCHEDULE_MS[index]
    var z = jitterSeed + (attempt.toLong() + 1L) * -7046029254386353131L // 0x9E3779B97F4A7C15
    z = (z xor (z ushr 30)) * -4658895280553007687L // 0xBF58476D1CE4E5B9
    z = (z xor (z ushr 27)) * -7723592293110705685L // 0x94D049BB133111EB
    z = z xor (z ushr 31)
    val jitter = ((z % 250L) + 250L) % 250L
    return base + jitter
}
