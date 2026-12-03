package com.aegislan.app.data

import org.json.JSONArray
import org.json.JSONObject

data class ServerInfo(
    val app: String,
    val version: String,
    val hostname: String,
    val rootName: String,
    val mode: String,
    val port: Int,
    val readRequiresAuth: Boolean,
    val writeRequiresAuth: Boolean,
    val writesEnabled: Boolean,
    val requiresPin: Boolean,
    val authenticated: Boolean,
    val canWrite: Boolean,
    val instanceId: String,
    val sid: String,
    val uploadLimit: Long,
    // Null while the server's first vault census is still running in the
    // background (v2.2.2: /api/info reports summary=null +
    // summary_pending=true instead of blocking on the walk). The UI shows
    // a placeholder rather than a wrong "0".
    val files: Long?,
    val dirs: Long?,
    val bytes: Long?,
    val summaryPending: Boolean,
    val urls: List<String>,
) {
    val modeLabel: String
        get() = when (mode) {
            "balanced" -> "Balanced"
            "read-only" -> "Read only"
            "locked" -> "Locked"
            "open-rw" -> "Open"
            else -> mode.replaceFirstChar { it.uppercase() }
        }

    companion object {
        fun from(json: JSONObject): ServerInfo {
            val summary = json.optJSONObject("summary")
            val urls = mutableListOf<String>()
            json.optJSONArray("urls")?.let { array ->
                for (i in 0 until array.length()) {
                    array.optString(i).takeIf { it.isNotBlank() }?.let(urls::add)
                }
            }
            return ServerInfo(
                app = json.optString("app", "AegisLAN"),
                version = json.optString("version", "2.1.0"),
                hostname = json.optString("hostname", "LAN"),
                rootName = json.optString("root_name", "Vault"),
                mode = json.optString("mode", "balanced"),
                port = json.optInt("port", 8080),
                readRequiresAuth = json.optBoolean("read_requires_auth", false),
                writeRequiresAuth = json.optBoolean("write_requires_auth", false),
                writesEnabled = json.optBoolean("writes_enabled", true),
                requiresPin = json.optBoolean("requires_pin", false),
                authenticated = json.optBoolean("authenticated", false),
                canWrite = json.optBoolean("can_write", false),
                instanceId = json.optString("instance_id", ""),
                sid = json.optString("sid", ""),
                uploadLimit = json.optLong("upload_limit", 0L),
                files = summary?.optLong("files"),
                dirs = summary?.optLong("dirs"),
                bytes = summary?.optLong("bytes"),
                summaryPending = json.optBoolean("summary_pending", false),
                urls = urls,
            )
        }
    }
}

data class VaultEntry(
    val name: String,
    val path: String,
    val isDir: Boolean,
    val size: Long,
    val modifiedMs: Long,
    val mime: String,
    val kind: String,
    val previewable: Boolean,
) {
    companion object {
        fun from(json: JSONObject): VaultEntry = VaultEntry(
            name = json.optString("name"),
            path = json.optString("path"),
            isDir = json.optBoolean("is_dir", false),
            size = json.optLong("size", 0L),
            modifiedMs = json.optLong("modified_ms", 0L),
            mime = json.optString("mime", "application/octet-stream"),
            kind = json.optString("kind", "file"),
            previewable = json.optBoolean("previewable", false),
        )

        fun list(json: JSONObject): List<VaultEntry> {
            val array = json.optJSONArray("entries") ?: return emptyList()
            return (0 until array.length()).mapNotNull { index ->
                array.optJSONObject(index)?.let(::from)
            }
        }

        fun results(json: JSONObject): List<VaultEntry> {
            val array = json.optJSONArray("results") ?: return emptyList()
            return (0 until array.length()).mapNotNull { index ->
                array.optJSONObject(index)?.let(::from)
            }
        }
    }
}

data class LogEntry(
    val id: Long,
    val timestamp: String,
    val level: String,
    val category: String,
    val ip: String,
    val method: String,
    val status: Int,
    val path: String,
    val detail: String,
    val latencyMs: Double,
) {
    companion object {
        fun list(json: JSONObject): List<LogEntry> {
            val array: JSONArray = json.optJSONArray("entries") ?: return emptyList()
            return (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                LogEntry(
                    id = item.optLong("id"),
                    timestamp = item.optString("ts"),
                    level = item.optString("level", "info"),
                    category = item.optString("category"),
                    ip = item.optString("ip"),
                    method = item.optString("method"),
                    status = item.optInt("status"),
                    path = item.optString("path"),
                    detail = item.optString("detail"),
                    latencyMs = item.optDouble("latency_ms", 0.0),
                )
            }
        }
    }
}

data class DiscoveredServer(
    val url: String,
    val hostname: String,
    val root: String,
    val mode: String,
    val requiresPin: Boolean,
)

data class SavedSession(val serverUrl: String, val token: String)
