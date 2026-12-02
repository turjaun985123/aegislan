package com.aegislan.app.data

import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okio.BufferedSink
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit

class ApiException(
    val statusCode: Int,
    val code: String,
    override val message: String,
) : IOException(message)

/**
 * Small, dependency-light client for the AegisLAN HTTP API.
 *
 * Security notes:
 * - Every mutating request carries `X-AegisLAN: 1`, matching the server's CSRF gate.
 * - The session token travels as `Authorization: Bearer ...` and is never logged.
 * - The base URL is restricted to http(s) and must have a host; credentials in
 *   URLs are rejected.
 */
class ApiClient(
    baseUrl: String,
    private val token: String? = null,
    client: OkHttpClient? = null,
) {
    val baseUrl: HttpUrl = normalizeServerUrl(baseUrl).toHttpUrlOrNull()
        ?: throw IllegalArgumentException("Invalid server address")

    private val http: OkHttpClient = client ?: defaultClient()

    fun authenticate(pin: String): String {
        val payload = JSONObject().put("pin", pin).toString()
        val request = Request.Builder()
            .url(url("/api/auth"))
            .post(payload.toRequestBody(JSON_MEDIA))
            .header(HEADER_CSRF, "1")
            .build()
        val json = execute(request)
        val value = json.optString("token")
        if (value.isBlank()) throw ApiException(500, "NO_TOKEN", "The server did not return a session token")
        return value
    }

    /**
     * Redeems a single-use pairing ticket from a scanned QR code. Mirrors
     * [authenticate]: the server's error `code` (e.g. PAIR_TICKET_INVALID,
     * SERVER_MISMATCH, RATE_LIMITED) is carried on the thrown [ApiException].
     * The ticket is sent only in the request body, never in a URL.
     */
    suspend fun pair(ticket: String, sid: String): String {
        val payload = JSONObject().put("ticket", ticket).put("sid", sid).toString()
        val request = Request.Builder()
            .url(url("/api/pair"))
            .post(payload.toRequestBody(JSON_MEDIA))
            .header(HEADER_CSRF, "1")
            .build()
        val json = execute(request)
        val value = json.optString("token")
        if (value.isBlank()) throw ApiException(500, "NO_TOKEN", "The server did not return a session token")
        return value
    }

    fun info(): ServerInfo = ServerInfo.from(execute(get("/api/info")))

    fun session(): JSONObject = execute(get("/api/session"))

    fun list(path: String): List<VaultEntry> {
        val url = urlBuilder("/api/list").addQueryParameter("path", path).build()
        return VaultEntry.list(execute(get(url)))
    }

    fun search(query: String, path: String = "/"): List<VaultEntry> {
        val url = urlBuilder("/api/search")
            .addQueryParameter("q", query)
            .addQueryParameter("path", path)
            .build()
        return VaultEntry.results(execute(get(url)))
    }

    fun logs(limit: Int = 120): List<LogEntry> {
        val url = urlBuilder("/api/logs").addQueryParameter("limit", limit.toString()).build()
        return LogEntry.list(execute(get(url)))
    }

    fun preview(path: String): String {
        val url = urlBuilder("/api/preview").addQueryParameter("path", path).build()
        return execute(get(url)).optString("text")
    }

    fun mkdir(parent: String, name: String) {
        postJson("/api/mkdir", JSONObject().put("path", parent).put("name", name))
    }

    fun rename(path: String, name: String) {
        postJson("/api/rename", JSONObject().put("path", path).put("name", name))
    }

    fun delete(path: String) {
        val url = urlBuilder("/api/entry")
            .addQueryParameter("path", path)
            .addQueryParameter("confirm", "1")
            .build()
        execute(mutating(Request.Builder().url(url)).delete().build())
    }

    fun upload(
        file: File,
        directory: String,
        name: String,
        mime: String,
        onProgress: (Float) -> Unit,
    ): JSONObject {
        val media = mime.takeIf { it.isNotBlank() }?.toMediaTypeOrNull()
            ?: "application/octet-stream".toMediaTypeOrNull()
        val length = file.length()
        val body = object : RequestBody() {
            override fun contentType() = media
            override fun contentLength(): Long = length
            override fun writeTo(sink: BufferedSink) {
                file.inputStream().use { input ->
                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                    var sent = 0L
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        sink.write(buffer, 0, read)
                        sent += read
                        if (length > 0L) {
                            onProgress((sent.toDouble() / length.toDouble()).toFloat().coerceIn(0f, 1f))
                        }
                    }
                }
            }
        }
        val url = urlBuilder("/api/file")
            .addQueryParameter("path", directory)
            .addQueryParameter("name", name)
            .build()
        val request = mutating(Request.Builder().url(url))
            .put(body)
            .build()
        return execute(request)
    }

    /**
     * Streams `GET /api/file?path=…` into [sink], invoking [onProgress] with
     * the cumulative bytes read and the total content length (null when the
     * server did not send one). Blocking — call off the main thread.
     *
     * The token travels only in the `Authorization` header (via [authorized]);
     * it is never placed in the URL. The sink is NOT closed: the caller owns
     * it (e.g. a MediaStore stream from [DownloadStore]).
     *
     * @throws ApiException on a non-2xx response (server `code` when present)
     * @throws IOException on transport failure or an empty body
     */
    fun downloadTo(
        path: String,
        sink: java.io.OutputStream,
        onProgress: (read: Long, total: Long?) -> Unit,
    ) {
        val request = get(urlBuilder("/api/file").addQueryParameter("path", path).build())
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                val text = response.body?.string().orEmpty()
                throw ApiException(
                    response.code,
                    parseErrorMessageCode(text) ?: "DOWNLOAD_FAILED",
                    parseErrorMessage(text) ?: "Download failed (${response.code})",
                )
            }
            val body = response.body ?: throw IOException("The server returned an empty file")
            val total = body.contentLength().takeIf { it >= 0L }
            body.byteStream().use { input ->
                val buffer = ByteArray(DOWNLOAD_BUFFER_SIZE)
                var readTotal = 0L
                onProgress(0L, total)
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    sink.write(buffer, 0, read)
                    readTotal += read
                    onProgress(readTotal, total)
                }
                sink.flush()
            }
        }
    }

    /** Legacy file-target download; thin wrapper over [downloadTo]. */
    fun download(path: String, target: File) {
        target.parentFile?.mkdirs()
        target.outputStream().use { output ->
            downloadTo(path, output) { _, _ -> }
        }
    }

    fun logout() {
        execute(mutating(Request.Builder().url(url("/api/logout"))).post(EMPTY_BODY).build())
    }

    fun fileUrl(path: String): String =
        urlBuilder("/api/file").addQueryParameter("path", path).build().toString()

    fun close() {
        http.dispatcher.executorService.shutdown()
        http.connectionPool.evictAll()
    }

    private fun get(url: HttpUrl): Request = authorized(Request.Builder().url(url)).get().build()

    private fun get(path: String): Request = get(url(path))

    private fun authorized(builder: Request.Builder): Request.Builder = builder.apply {
        token?.takeIf { it.isNotBlank() }?.let { header("Authorization", "Bearer $it") }
    }

    private fun mutating(builder: Request.Builder): Request.Builder =
        authorized(builder).header(HEADER_CSRF, "1")

    private fun url(path: String): HttpUrl = urlBuilder(path).build()

    private fun urlBuilder(path: String): HttpUrl.Builder =
        baseUrl.newBuilder().encodedPath(path).query(null).fragment(null)

    private fun postJson(path: String, payload: JSONObject): JSONObject {
        val request = mutating(Request.Builder().url(url(path)))
            .post(payload.toString().toRequestBody(JSON_MEDIA))
            .build()
        return execute(request)
    }

    private fun execute(request: Request): JSONObject {
        http.newCall(request).execute().use { response ->
            val text = response.body?.string().orEmpty()
            val json = if (text.isBlank()) {
                JSONObject()
            } else {
                runCatching { JSONObject(text) }.getOrElse {
                    throw ApiException(response.code, "BAD_RESPONSE", "The server sent an unreadable response")
                }
            }
            if (!response.isSuccessful) {
                throw ApiException(
                    response.code,
                    json.optString("code", "HTTP_${response.code}"),
                    json.optString("error").ifBlank { "Request failed (${response.code})" },
                )
            }
            return json
        }
    }

    private fun parseErrorMessage(text: String): String? =
        runCatching { JSONObject(text).optString("error") }.getOrNull()?.takeIf { it.isNotBlank() }

    private fun parseErrorMessageCode(text: String): String? =
        runCatching { JSONObject(text).optString("code") }.getOrNull()?.takeIf { it.isNotBlank() }

    companion object {
        private const val HEADER_CSRF = "X-AegisLAN"
        private const val DOWNLOAD_BUFFER_SIZE = 64 * 1024
        private val JSON_MEDIA = "application/json; charset=utf-8".toMediaTypeOrNull()
        private val EMPTY_BODY = ByteArray(0).toRequestBody(null)

        fun defaultClient(): OkHttpClient = OkHttpClient.Builder()
            .connectTimeout(6, TimeUnit.SECONDS)
            .readTimeout(45, TimeUnit.SECONDS)
            .writeTimeout(10, TimeUnit.MINUTES)
            .retryOnConnectionFailure(true)
            .build()

        fun normalizeServerUrl(raw: String): String {
            var value = raw.trim()
            require(value.isNotEmpty()) { "Enter the server address" }
            if (!value.startsWith("http://", ignoreCase = true) &&
                !value.startsWith("https://", ignoreCase = true)
            ) {
                value = "http://$value"
            }
            val parsed = value.toHttpUrlOrNull()
                ?: throw IllegalArgumentException("That address is not valid")
            require(parsed.username.isEmpty() && parsed.password.isEmpty()) {
                "Do not put credentials in the server address"
            }
            val explicitPort = Regex("^[^/]+:\\d+").containsMatchIn(value.substringAfter("://"))
            val builder = parsed.newBuilder()
                .encodedPath("/")
                .query(null)
                .fragment(null)
            if (!explicitPort) builder.port(8080)
            return builder.build().toString().trimEnd('/')
        }
    }
}
