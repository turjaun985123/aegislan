package com.aegislan.app.data

/**
 * Parsing for scanned QR payloads (pairing protocol v1, frozen W1 contract §1).
 *
 * Pure Kotlin — no Android imports — so it is unit-testable on the JVM.
 *
 * Payloads:
 * - `aegislan://pair?v=1&url=<pct-encoded base URL>&t=<ticket>&sid=<sid>[&n=<name>]`
 *   → [ScanResult.Pair]. The ticket is single-use and short-lived; it is never
 *   persisted by the client.
 * - A bare `http(s)://…` URL (or the legacy `…url=<url>…` form) → [ScanResult.Legacy],
 *   which keeps today's fill-the-URL-field + PIN flow.
 * - A pair payload with an unknown version → [ScanResult.Unsupported]; it is
 *   never partially interpreted.
 * - Anything else → [ScanResult.Invalid].
 */
sealed interface ScanResult {
    data class Legacy(val url: String) : ScanResult

    data class Pair(
        val url: String,
        val ticket: String,
        val sid: String,
        val name: String?,
    ) : ScanResult

    data class Unsupported(val version: Int) : ScanResult

    data object Invalid : ScanResult
}

private const val PAIR_PREFIX = "aegislan://pair"

fun parseScan(raw: String): ScanResult {
    val text = raw.trim()
    if (text.isEmpty()) return ScanResult.Invalid
    if (text.startsWith(PAIR_PREFIX, ignoreCase = true)) {
        val boundary = text.getOrNull(PAIR_PREFIX.length)
        if (boundary != null && boundary != '?' && boundary != '/') return ScanResult.Invalid
        return parsePairPayload(text)
    }
    val legacy = extractLegacyUrl(text) ?: return ScanResult.Invalid
    return ScanResult.Legacy(legacy)
}

private fun parsePairPayload(text: String): ScanResult {
    val query = text.substringAfter('?', "")
        .substringBefore('#')
    if (query.isBlank()) return ScanResult.Invalid

    val params = LinkedHashMap<String, String>()
    for (part in query.split('&')) {
        if (part.isEmpty()) continue
        val key = percentDecode(part.substringBefore('=')) ?: return ScanResult.Invalid
        val value = percentDecode(part.substringAfter('=', "")) ?: return ScanResult.Invalid
        if (params.put(key, value) != null) return ScanResult.Invalid // duplicate param
    }

    val versionRaw = params["v"] ?: return ScanResult.Invalid
    if (versionRaw != "1") {
        return ScanResult.Unsupported(versionRaw.toIntOrNull() ?: -1)
    }

    val urlRaw = params["url"]?.takeIf { it.isNotBlank() } ?: return ScanResult.Invalid
    val url = extractLegacyUrl(urlRaw) ?: return ScanResult.Invalid

    // A pair payload without a ticket degrades to the legacy PIN flow for the
    // same server; a ticket without its server id is malformed, not legacy.
    val ticket = params["t"]?.takeIf { it.isNotBlank() } ?: return ScanResult.Legacy(url)
    val sid = params["sid"]?.takeIf { it.isNotBlank() } ?: return ScanResult.Invalid

    return ScanResult.Pair(
        url = url,
        ticket = ticket,
        sid = sid,
        name = params["n"]?.takeIf { it.isNotBlank() },
    )
}

/**
 * Extracts a server URL from a legacy payload, preserving the behaviour of the
 * scanner's original `extractServerUrl`: a bare http(s) URL is taken as-is, and
 * any payload carrying a `url=` parameter yields that parameter's value.
 * Returns null when there is no usable http(s) URL with a host. Credentials in
 * the URL are rejected (matching [ApiClient.normalizeServerUrl]).
 */
fun extractLegacyUrl(raw: String): String? {
    val text = raw.trim()
    val candidate = when {
        text.startsWith("http://", ignoreCase = true) ||
            text.startsWith("https://", ignoreCase = true) -> text
        text.contains("url=", ignoreCase = true) -> {
            val start = text.indexOf("url=", ignoreCase = true) + "url=".length
            text.substring(start).substringBefore("&").trim()
        }
        else -> return null
    }
    if (candidate.isBlank()) return null
    if (!isValidServerUrl(candidate)) return null
    return candidate.trimEnd('/')
}

/** http/https scheme, a non-blank host, and no embedded credentials. */
private fun isValidServerUrl(candidate: String): Boolean {
    val schemeEnd = candidate.indexOf("://")
    if (schemeEnd <= 0) return false
    val scheme = candidate.substring(0, schemeEnd).lowercase()
    if (scheme != "http" && scheme != "https") return false
    val authority = candidate.substring(schemeEnd + 3)
        .substringBefore('/')
        .substringBefore('?')
        .substringBefore('#')
    if (authority.isBlank()) return false
    if (authority.contains('@')) return false // credentials in the URL
    val host = if (authority.startsWith('[')) {
        authority.substringAfter('[').substringBefore(']') // IPv6 literal
    } else {
        authority.substringBefore(':')
    }
    return host.isNotBlank()
}

/**
 * Percent-decodes a query value as UTF-8. Returns null on a malformed `%`
 * sequence or invalid UTF-8. `+` is left literal: the server percent-encodes
 * reserved characters, so a raw `+` is data, not a space.
 */
private fun percentDecode(value: String): String? {
    if (!value.contains('%')) return value
    val bytes = ArrayList<Byte>(value.length)
    var i = 0
    while (i < value.length) {
        val c = value[i]
        if (c == '%') {
            if (i + 2 >= value.length) return null
            val hi = value[i + 1].digitToIntOrNull(16) ?: return null
            val lo = value[i + 2].digitToIntOrNull(16) ?: return null
            bytes.add(((hi shl 4) or lo).toByte())
            i += 3
        } else {
            for (b in c.toString().toByteArray(Charsets.UTF_8)) bytes.add(b)
            i++
        }
    }
    return runCatching { String(bytes.toByteArray(), Charsets.UTF_8) }.getOrNull()
}
