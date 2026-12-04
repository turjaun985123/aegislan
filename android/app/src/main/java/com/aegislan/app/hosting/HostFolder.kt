package com.aegislan.app.hosting

/**
 * The folder a hosting session serves: either the app-managed vault
 * folder (always openable by the native server) or a user-picked
 * folder resolved from a SAF tree URI to a real filesystem path.
 *
 * Why two kinds: since Android 11 (scoped storage), an app may not
 * open arbitrary shared-storage folders by path — the native server
 * runs in this app's process and inherits the restriction. v2.4.0
 * shipped with that limit surfaced in the UI; **v2.4.1 adds the
 * user's explicitly approved all-files-access grant** (see
 * [HostingAccessFlow]): once granted, a picked folder on the primary
 * volume resolves to a real path and the server opens it like any
 * other folder. Without the grant, the v2.4.0 behaviour stands — the
 * start fails with a permission error and the UI steers the user
 * here. The app vault folder lives in app-specific external storage,
 * which is always openable — and visible to a PC over USB. Either
 * way, safe_vfs keeps the server confined to the one picked folder;
 * the permission never widens what the server can reach.
 */
data class HostFolderChoice(
    val displayName: String,
    /** Real filesystem path for the native server, or null until chosen. */
    val path: String?,
    val isAppVault: Boolean,
) {
    companion object {
        fun appVault(path: String): HostFolderChoice =
            HostFolderChoice(displayName = "App vault folder", path = path, isAppVault = true)
    }
}

/**
 * SAF tree document-id → real path resolution. A tree document id
 * looks like `primary:Download/Trip` (internal storage) or
 * `1234-5678:Music` (a removable volume whose id is its serial).
 * Pure function — driven by `HostFolderResolveTest`.
 */
object HostFolderResolver {
    /**
     * @param documentId the value of `DocumentsContract.getTreeDocumentId`
     * @param primaryRoot absolute path of the primary shared storage
     *   (`Environment.getExternalStorageDirectory()`)
     * @return the real path, or null when the volume has no plain path
     *   (e.g. the synthetic "home" documents volume)
     */
    fun resolveTreeDocumentId(documentId: String, primaryRoot: String): String? {
        val colon = documentId.indexOf(':')
        if (colon < 0) return null
        val volume = documentId.substring(0, colon)
        val relative = documentId.substring(colon + 1).trim('/')
        if (volume.isEmpty()) return null
        return when {
            volume.equals("primary", ignoreCase = true) ->
                if (relative.isEmpty()) primaryRoot else "$primaryRoot/$relative"
            volume.equals("home", ignoreCase = true) -> null
            else ->
                if (relative.isEmpty()) "/storage/$volume" else "/storage/$volume/$relative"
        }
    }

    /** A short human name for a picked tree: the last path segment, else the volume. */
    fun displayNameFor(documentId: String): String {
        val colon = documentId.indexOf(':')
        if (colon < 0) return "Picked folder"
        val relative = documentId.substring(colon + 1).trim('/')
        if (relative.isNotEmpty()) return relative.substringAfterLast('/')
        val volume = documentId.substring(0, colon)
        return if (volume.equals("primary", ignoreCase = true)) "Internal storage" else "Storage card"
    }
}
