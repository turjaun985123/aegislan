package com.aegislan.app

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Guards for the Connect screen layout defects the user photographed on
 * 2026-12-03 (light mode screenshot, PIN area circled):
 *
 *  1. The 6th PIN box was clipped to a sliver: six fixed 46dp boxes +
 *     five 9dp gaps need 321dp, but the card's content width is
 *     screen − 76dp (20dp screen padding + 18dp card padding, both
 *     sides) — 284dp on a 360dp phone. The boxes must share the width
 *     by weight instead.
 *  2. The header text slid under the status bar: insets padding was
 *     applied AFTER verticalScroll, making it part of the scrolling
 *     content. Insets must frame the scroll area, not ride inside it.
 *  3. A detached wooden Ledge above the pairing card read as a stray
 *     brown band; the Shelf Connect design puts the card on clean paper.
 *  4. The error banner used the candy-pink errorContainer fill; the
 *     Shelf treatment is a plain surface, ink text, and the clay accent
 *     confined to an icon (typographic-status law).
 *
 * Same two-layer style as DarkThemeContrastTest: these are source-chain
 * assertions because a JVM unit test cannot measure Compose layout, and
 * this environment has no emulator. The layout itself is correct by
 * construction (weight-shared boxes cannot overflow), and the user's
 * phone re-check is the visual acceptance.
 */
class ConnectLayoutGuardTest {

    private fun sourceFile(relativeFromAppModule: String): File {
        val candidates = listOf(
            File(relativeFromAppModule), // working dir = android/app (Gradle default)
            File("app/$relativeFromAppModule"), // working dir = android/
            File("android/app/$relativeFromAppModule"), // working dir = repo root
        )
        return candidates.firstOrNull { it.isFile }
            ?: throw AssertionError(
                "Guard could not locate $relativeFromAppModule from ${File(".").absolutePath}",
            )
    }

    private fun connectSource(): String =
        sourceFile("src/main/java/com/aegislan/app/ui/screens/ConnectScreen.kt").readText()

    @Test
    fun pinBoxesShareAvailableWidthByWeight() {
        val source = connectSource()
        assertTrue(
            "PIN boxes must size by weight(1f) so all six always fit the card",
            source.contains(".weight(1f)"),
        )
        assertFalse(
            "PIN boxes must not go back to a fixed 46.dp width: " +
                "6×46 + 5×9 gaps = 321dp > the 284dp card content width " +
                "on a 360dp phone, which clipped the 6th box to a sliver.",
            source.contains("width = 46.dp"),
        )
    }

    @Test
    fun statusBarInsetsFrameTheScrollArea() {
        val source = connectSource()
        // Both needles carry their call parens so the import lines
        // (which name the same functions without them) cannot match.
        val insets = source.indexOf(".statusBarsPadding()")
        val scroll = source.indexOf(".verticalScroll(")
        assertTrue("ConnectScreen must apply statusBarsPadding", insets >= 0)
        assertTrue("ConnectScreen must scroll its content", scroll >= 0)
        assertTrue(
            "statusBarsPadding must come BEFORE verticalScroll in the " +
                "modifier chain: applied after it, the padding scrolls " +
                "away with the content and the header slides under the " +
                "status bar (the user's screenshot).",
            insets < scroll,
        )
    }

    @Test
    fun noDetachedLedgeAboveTheConnectCard() {
        val source = connectSource()
        assertFalse(
            "The Connect card must not be preceded by a detached Ledge(): " +
                "floating on the paper ground it reads as a stray brown " +
                "band (the user's screenshot).",
            source.contains("Ledge("),
        )
    }

    @Test
    fun errorBannerIsNotPinkFilled() {
        val source = connectSource()
        assertFalse(
            "The Connect error banner must not use the errorContainer " +
                "fill (candy pink in the light scheme): Shelf errors sit " +
                "on the plain surface with ink text and a clay icon.",
            // The colour-scheme access is the usage; the bare word can
            // legitimately appear in comments explaining the change.
            source.contains("colorScheme.errorContainer"),
        )
    }
}
