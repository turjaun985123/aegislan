package com.aegislan.app

import com.aegislan.app.data.dedupeName
import com.aegislan.app.data.sanitizeDownloadName
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * JVM unit tests for the pure download-name helpers in Downloads.kt
 * (W1 contract §3: never silent overwrite, no path traversal in display names).
 */
class DownloadNameTest {

    // -- sanitizeDownloadName ---------------------------------------------

    @Test
    fun plainNamePassesThrough() {
        assertEquals("report.pdf", sanitizeDownloadName("report.pdf"))
    }

    @Test
    fun pathTraversalCollapsesToFinalSegment() {
        assertEquals("passwd", sanitizeDownloadName("../../etc/passwd"))
    }

    @Test
    fun nestedPathCollapsesToFinalSegment() {
        assertEquals("photo.jpg", sanitizeDownloadName("vault/trips/2026/photo.jpg"))
    }

    @Test
    fun backslashSegmentsAreStripped() {
        assertEquals("evil.apk", sanitizeDownloadName("..\\..\\evil.apk"))
    }

    @Test
    fun mixedSeparatorsAreStripped() {
        assertEquals("c.txt", sanitizeDownloadName("a/b\\c.txt"))
    }

    @Test
    fun blankNameFallsBackToDownload() {
        assertEquals("download", sanitizeDownloadName(""))
        assertEquals("download", sanitizeDownloadName("   "))
    }

    @Test
    fun dotNamesFallBackToDownload() {
        assertEquals("download", sanitizeDownloadName("."))
        assertEquals("download", sanitizeDownloadName(".."))
        assertEquals("download", sanitizeDownloadName("../.."))
    }

    @Test
    fun surroundingWhitespaceIsTrimmed() {
        assertEquals("notes.txt", sanitizeDownloadName("  notes.txt  "))
    }

    @Test
    fun controlCharactersAreStripped() {
        assertEquals("file.txt", sanitizeDownloadName("fi\u0001le\u0007.txt"))
        assertEquals("ab", sanitizeDownloadName("a\u0000b"))
        assertEquals("ab", sanitizeDownloadName("a\tb"))
    }

    @Test
    fun trailingSeparatorFallsBackToDownload() {
        assertEquals("download", sanitizeDownloadName("folder/"))
    }

    // -- dedupeName ---------------------------------------------------------

    private fun existsIn(vararg names: String): (String) -> Boolean {
        val set = names.toSet()
        return { it in set }
    }

    @Test
    fun noConflictReturnsNameUnchanged() {
        assertEquals("report.pdf", dedupeName("report.pdf", existsIn()))
    }

    @Test
    fun oneConflictAppendsOneBeforeExtension() {
        assertEquals("report (1).pdf", dedupeName("report.pdf", existsIn("report.pdf")))
    }

    @Test
    fun twoConflictsAppendTwo() {
        assertEquals(
            "report (2).pdf",
            dedupeName("report.pdf", existsIn("report.pdf", "report (1).pdf")),
        )
    }

    @Test
    fun extensionlessNameAppendsSuffixAtEnd() {
        assertEquals("README (1)", dedupeName("README", existsIn("README")))
    }

    @Test
    fun dotfileTreatedAsExtensionless() {
        assertEquals(".env (1)", dedupeName(".env", existsIn(".env")))
    }

    @Test
    fun multiDotNameSplitsAtLastDot() {
        assertEquals(
            "archive.tar (1).gz",
            dedupeName("archive.tar.gz", existsIn("archive.tar.gz")),
        )
    }

    @Test
    fun skipsTakenSuffixesUntilFree() {
        assertEquals(
            "a (3).txt",
            dedupeName("a.txt", existsIn("a.txt", "a (1).txt", "a (2).txt")),
        )
    }
}
