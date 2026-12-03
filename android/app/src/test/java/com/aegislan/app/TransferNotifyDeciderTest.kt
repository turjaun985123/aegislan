package com.aegislan.app

import com.aegislan.app.data.TransferEvent
import com.aegislan.app.data.TransferNotifyDecider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Transfer-notification decision logic (v2.2.3). Pure JVM tests over
 * TransferNotifyDecider: which transitions produce a notification,
 * the toggle/permission gate, and batch coalescing (a multi-select
 * burst becomes one summary per kind+outcome, never a flood).
 */
class TransferNotifyDeciderTest {

    private fun done(
        kind: TransferEvent.Kind,
        name: String,
        size: Long = 0,
    ) = TransferEvent(kind, TransferEvent.Outcome.COMPLETED, name, sizeBytes = size)

    private fun failed(
        kind: TransferEvent.Kind,
        name: String,
        reason: String? = null,
    ) = TransferEvent(kind, TransferEvent.Outcome.FAILED, name, reason = reason)

    @Test
    fun gateRequiresToggleAndPermission() {
        assertTrue(TransferNotifyDecider.gateOpen(enabled = true, permissionGranted = true))
        assertFalse(TransferNotifyDecider.gateOpen(enabled = false, permissionGranted = true))
        assertFalse(TransferNotifyDecider.gateOpen(enabled = true, permissionGranted = false))
        assertFalse(TransferNotifyDecider.gateOpen(enabled = false, permissionGranted = false))
    }

    @Test
    fun singleDownloadCompletionShowsNameAndSize() {
        val planned = TransferNotifyDecider.plan(
            listOf(done(TransferEvent.Kind.DOWNLOAD, "report.pdf", size = 2_500_000)),
        )
        assertEquals(1, planned.size)
        assertEquals("Download complete", planned[0].title)
        assertTrue(planned[0].text.startsWith("report.pdf · "))
        assertTrue(planned[0].text.contains("MB"))
        assertEquals(TransferNotifyDecider.TAB_DOWNLOADS, planned[0].tab)
    }

    @Test
    fun singleUploadCompletionGoesToActivityTab() {
        val planned = TransferNotifyDecider.plan(
            listOf(done(TransferEvent.Kind.UPLOAD, "photo.jpg")),
        )
        assertEquals(1, planned.size)
        assertEquals("Upload complete", planned[0].title)
        assertEquals("photo.jpg", planned[0].text)
        assertEquals(TransferNotifyDecider.TAB_ACTIVITY, planned[0].tab)
    }

    @Test
    fun failureCarriesShortReasonAndNoStackTrace() {
        val planned = TransferNotifyDecider.plan(
            listOf(
                failed(
                    TransferEvent.Kind.DOWNLOAD,
                    "movie.mkv",
                    reason = "Can't connect. Is AegisLAN running on the same Wi-Fi?",
                ),
            ),
        )
        assertEquals(1, planned.size)
        assertEquals("Download failed", planned[0].title)
        assertTrue(planned[0].text.contains("movie.mkv"))
        assertTrue(planned[0].text.contains("Can't connect"))
        assertFalse(planned[0].text.contains("Exception"))
        assertFalse(planned[0].text.contains("\n"))
    }

    @Test
    fun batchCompletionCollapsesToOneSummaryPerGroup() {
        val planned = TransferNotifyDecider.plan(
            listOf(
                done(TransferEvent.Kind.DOWNLOAD, "a.txt"),
                done(TransferEvent.Kind.DOWNLOAD, "b.txt"),
                done(TransferEvent.Kind.DOWNLOAD, "c.txt"),
                done(TransferEvent.Kind.UPLOAD, "x.png"),
                failed(TransferEvent.Kind.DOWNLOAD, "d.bin", reason = "Server error"),
            ),
        )
        // 3 download-done -> 1 summary; 1 upload-done -> 1; 1 download-failed -> 1.
        assertEquals(3, planned.size)
        val summary = planned.first { it.title == "3 downloads complete" }
        assertTrue(summary.text.contains("a.txt"))
        assertTrue(summary.text.contains("c.txt"))
        assertEquals(TransferNotifyDecider.TAB_DOWNLOADS, summary.tab)
    }

    @Test
    fun idsAreStablePerKindAndOutcome() {
        val a = TransferNotifyDecider.plan(listOf(done(TransferEvent.Kind.DOWNLOAD, "a")))
        val b = TransferNotifyDecider.plan(listOf(done(TransferEvent.Kind.DOWNLOAD, "b")))
        assertEquals(a[0].id, b[0].id)
        val c = TransferNotifyDecider.plan(listOf(failed(TransferEvent.Kind.DOWNLOAD, "a")))
        assertTrue(a[0].id != c[0].id)
    }

    @Test
    fun emptyBurstPlansNothing() {
        assertTrue(TransferNotifyDecider.plan(emptyList()).isEmpty())
    }
}
