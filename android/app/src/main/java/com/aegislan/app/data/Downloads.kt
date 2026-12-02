package com.aegislan.app.data

import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream

/**
 * Persistent download destination: the public `Download/AegisLan` folder
 * (W1 contract §3). Downloads survive the app, unlike the old cacheDir flow.
 *
 * Pure name helpers ([sanitizeDownloadName], [dedupeName]) live at top level
 * with no Android imports so they are JVM-unit-testable.
 */

// ---------------------------------------------------------------------------
// Pure helpers (no Android dependencies)
// ---------------------------------------------------------------------------

/**
 * Turns an untrusted server-supplied file name into a safe display name:
 * drops every path segment (both `/` and `\` separators, so `../../etc/passwd`
 * and `..\..\evil.apk` collapse to their final component), trims whitespace,
 * strips control characters, and falls back to `"download"` for blank or
 * dot-only names (`.`, `..`).
 */
fun sanitizeDownloadName(raw: String): String {
    val lastSegment = raw.substringAfterLast('/').substringAfterLast('\\')
    val cleaned = lastSegment.filter { !it.isISOControl() }.trim()
    return if (cleaned.isBlank() || cleaned.all { it == '.' }) "download" else cleaned
}

/**
 * Returns [name] unchanged when `exists(name)` is false; otherwise appends
 * `" (1)"`, `" (2)"`, … before the extension until a free name is found.
 * The extension is split at the last `.` only when that dot is not the first
 * character, so dotfiles like `.env` are treated as extensionless
 * (`.env` → `.env (1)`).
 */
fun dedupeName(name: String, exists: (String) -> Boolean): String {
    if (!exists(name)) return name
    val dot = name.lastIndexOf('.')
    val base = if (dot > 0) name.substring(0, dot) else name
    val ext = if (dot > 0) name.substring(dot) else ""
    var n = 1
    while (true) {
        val candidate = "$base ($n)$ext"
        if (!exists(candidate)) return candidate
        n++
    }
}

// ---------------------------------------------------------------------------
// DownloadStore
// ---------------------------------------------------------------------------

/**
 * Owns the lifecycle of one in-flight persisted download:
 *
 * `begin()` → `openOutputStream()` (stream via [ApiClient.downloadTo]) →
 * `complete()` on success or `abandon()` on ANY failure/cancel, so no
 * partial file is ever visible in `Download/AegisLan`.
 *
 * API 29+: inserts into the MediaStore Downloads collection with
 * `IS_PENDING=1`; `complete()` clears the flag, `abandon()` deletes the row.
 *
 * API 26–28: writes to a `<name>.part` file in the legacy public Downloads
 * directory; `complete()` renames it to the final name and media-scans it,
 * `abandon()` deletes the `.part` file.
 *
 * Legacy Uri choice (26–28): `res/xml/file_paths.xml` only exposes
 * `cache-path`, and this class may not edit `res/`, so FileProvider cannot
 * serve the legacy Downloads file (and raw `file://` Uris are blocked on
 * modern Android). Instead, `begin()` ALSO inserts a row into
 * `MediaStore.Files` with the deprecated-but-functional pre-29 `DATA`
 * column pointing at the final legacy path, so a stable `content://` Uri
 * exists from the start and is what [uriFor] returns. `abandon()` deletes
 * that row; the media scan on `complete()` keeps its metadata current.
 */
class DownloadStore(private val context: Context) {

    /** One in-flight (or finished) download. [uri] is always a content Uri. */
    class Handle internal constructor(
        val displayName: String,
        val uri: Uri,
        /** Legacy (API 26–28) backing file; null on API 29+. */
        val legacyFile: File?,
        /** Legacy `.part` file while streaming; null on API 29+. */
        val legacyPartFile: File?,
    )

    private val resolver get() = context.contentResolver

    private val useMediaStore: Boolean
        get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q

    /**
     * Reserves [displayName] (expected to be already sanitized + deduped by
     * the caller via [sanitizeDownloadName]/[dedupeName] + [exists]) and
     * returns a [Handle] to stream into.
     */
    @Suppress("DEPRECATION") // MediaStore.Files DATA column: legacy (pre-29) Uri strategy, see class doc.
    fun begin(displayName: String, mime: String?): Handle {
        val effectiveMime = mime?.takeIf { it.isNotBlank() } ?: DEFAULT_MIME
        return if (useMediaStore) {
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, displayName)
                put(MediaStore.Downloads.MIME_TYPE, effectiveMime)
                put(MediaStore.Downloads.RELATIVE_PATH, RELATIVE_PATH)
                put(MediaStore.Downloads.IS_PENDING, 1)
            }
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: throw IOException("Could not create a download entry for $displayName")
            Handle(displayName, uri, legacyFile = null, legacyPartFile = null)
        } else {
            val dir = legacyDir()
            val finalFile = File(dir, displayName)
            val partFile = File(dir, "$displayName.part")
            if (partFile.exists()) partFile.delete()
            partFile.createNewFile()
            // MediaStore.Files row (DATA = final path) so a content Uri
            // exists on legacy too — see class doc for the rationale.
            val values = ContentValues().apply {
                put(MediaStore.Files.FileColumns.DISPLAY_NAME, displayName)
                put(MediaStore.Files.FileColumns.MIME_TYPE, effectiveMime)
                put(MediaStore.Files.FileColumns.DATA, finalFile.absolutePath)
            }
            val uri = resolver.insert(MediaStore.Files.getContentUri("external"), values)
                ?: throw IOException("Could not create a download entry for $displayName")
            Handle(displayName, uri, legacyFile = finalFile, legacyPartFile = partFile)
        }
    }

    /** Opens the stream to write the download body into. Caller closes it. */
    fun openOutputStream(h: Handle): OutputStream {
        return if (useMediaStore) {
            resolver.openOutputStream(h.uri, "w")
                ?: throw IOException("Could not open the download for writing")
        } else {
            FileOutputStream(requireNotNull(h.legacyPartFile) { "Legacy handle without a .part file" })
        }
    }

    /** Marks the download finished and visible. Call after the stream closes. */
    fun complete(h: Handle) {
        if (useMediaStore) {
            val values = ContentValues().apply {
                put(MediaStore.Downloads.IS_PENDING, 0)
            }
            resolver.update(h.uri, values, null, null)
        } else {
            val part = requireNotNull(h.legacyPartFile) { "Legacy handle without a .part file" }
            val finalFile = requireNotNull(h.legacyFile) { "Legacy handle without a final file" }
            if (finalFile.exists()) finalFile.delete()
            if (!part.renameTo(finalFile)) {
                // Rename can fail across filesystems; fall back to copy+delete.
                part.copyTo(finalFile, overwrite = true)
                part.delete()
            }
            MediaScannerConnection.scanFile(
                context,
                arrayOf(finalFile.absolutePath),
                null,
                null,
            )
        }
    }

    /** Discards a failed/cancelled download: no partial file stays visible. */
    fun abandon(h: Handle) {
        runCatching { resolver.delete(h.uri, null, null) }
        h.legacyPartFile?.let { runCatching { if (it.exists()) it.delete() } }
        // On legacy the final file only appears via complete(); nothing to do.
    }

    /** The persisted content Uri for open/share actions. */
    fun uriFor(h: Handle): Uri = h.uri

    /** True when a completed download named [displayName] already exists. */
    fun exists(displayName: String): Boolean {
        return if (useMediaStore) {
            val projection = arrayOf(MediaStore.Downloads._ID)
            val selection = "${MediaStore.Downloads.DISPLAY_NAME} = ? AND " +
                "${MediaStore.Downloads.RELATIVE_PATH} = ?"
            val args = arrayOf(displayName, "$RELATIVE_PATH/")
            resolver.query(
                MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                projection,
                selection,
                args,
                null,
            )?.use { it.moveToFirst() } ?: false
        } else {
            File(legacyDir(), displayName).exists()
        }
    }

    private fun legacyDir(): File {
        @Suppress("DEPRECATION")
        val base = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        return File(base, LEGACY_FOLDER).apply { mkdirs() }
    }

    companion object {
        /** MediaStore RELATIVE_PATH value (no trailing slash) for API 29+. */
        const val RELATIVE_PATH = "Download/AegisLan"
        const val LEGACY_FOLDER = "AegisLan"
        const val DEFAULT_MIME = "application/octet-stream"
    }
}
