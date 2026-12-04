package com.aegislan.app

import com.aegislan.app.hosting.HostFolderResolver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * SAF tree document-id → real path resolution (v2.4.0 hosting). The
 * native server needs a filesystem path; these are the shapes
 * `DocumentsContract.getTreeDocumentId` actually returns.
 */
class HostFolderResolveTest {

    private val primary = "/storage/emulated/0"

    @Test
    fun primaryVolumeResolvesUnderTheStorageRoot() {
        assertEquals(
            "/storage/emulated/0/Download/Trip Photos",
            HostFolderResolver.resolveTreeDocumentId("primary:Download/Trip Photos", primary),
        )
    }

    @Test
    fun primaryRootItselfResolves() {
        assertEquals(primary, HostFolderResolver.resolveTreeDocumentId("primary:", primary))
        assertEquals(primary, HostFolderResolver.resolveTreeDocumentId("primary:/", primary))
    }

    @Test
    fun removableVolumeResolvesUnderStorage() {
        assertEquals(
            "/storage/1234-5678/Music",
            HostFolderResolver.resolveTreeDocumentId("1234-5678:Music", primary),
        )
        assertEquals(
            "/storage/1234-5678",
            HostFolderResolver.resolveTreeDocumentId("1234-5678:", primary),
        )
    }

    @Test
    fun homeVolumeHasNoPlainPath() {
        assertNull(HostFolderResolver.resolveTreeDocumentId("home:Documents", primary))
    }

    @Test
    fun malformedIdsAreRejected() {
        assertNull(HostFolderResolver.resolveTreeDocumentId("nocolon", primary))
        assertNull(HostFolderResolver.resolveTreeDocumentId(":Download", primary))
        assertNull(HostFolderResolver.resolveTreeDocumentId("", primary))
    }

    @Test
    fun displayNamesComeFromTheLastSegment() {
        assertEquals("Trip Photos", HostFolderResolver.displayNameFor("primary:Download/Trip Photos"))
        assertEquals("Internal storage", HostFolderResolver.displayNameFor("primary:"))
        assertEquals("Storage card", HostFolderResolver.displayNameFor("1234-5678:"))
        assertEquals("Music", HostFolderResolver.displayNameFor("1234-5678:Music"))
    }
}
