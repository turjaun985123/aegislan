package com.aegislan.app

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import com.aegislan.app.ui.theme.ShelfDark
import com.aegislan.app.ui.theme.ShelfLight
import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Guards for the Vault list icon defects the user photographed on
 * 2026-12-03 (dark mode screenshots, row icons circled):
 *
 *  I1. .md/.kts files rendered as full bright cream document pages on
 *      the dark list — glowing white blobs next to dark tiles. The
 *      dark page token must be a DARK tile colour; the bright paper
 *      page is the light treatment only (and light must not change).
 *  I2. The page graphic overflowed its tile and the extension label
 *      at its foot was half-clipped. The doc treatment must budget
 *      its height (compact variant under 44dp, weight spacer inside).
 *  I3. Folder / generic-file / page treatments sat at different
 *      optical sizes. Glyph kinds share one size in CoverArt.
 *  I4. The folder tile's plank strip read as a bright artifact line
 *      in dark mode at list scale. Dark list rows get a hairline.
 *
 * Source-chain + token assertions, same style as
 * DarkThemeContrastTest / ConnectLayoutGuardTest: no emulator exists
 * in this environment, so layout correctness is by construction and
 * the user's phone re-check is the visual acceptance.
 */
class VaultIconGuardTest {

    private fun sourceFile(relativeFromAppModule: String): File {
        val candidates = listOf(
            File(relativeFromAppModule),
            File("app/$relativeFromAppModule"),
            File("android/app/$relativeFromAppModule"),
        )
        return candidates.firstOrNull { it.isFile }
            ?: throw AssertionError(
                "Guard could not locate $relativeFromAppModule from ${File(".").absolutePath}",
            )
    }

    private fun commonSource(): String =
        sourceFile("src/main/java/com/aegislan/app/ui/components/Common.kt").readText()

    private fun vaultSource(): String =
        sourceFile("src/main/java/com/aegislan/app/ui/screens/VaultScreen.kt").readText()

    @Test
    fun darkPageTileIsDarkAndLightPageStaysPaper() {
        assertTrue(
            "Dark doc tile must be dark (luminance < 0.2): the bright " +
                "paper page glares on the dark list (user screenshot).",
            ShelfDark.page.luminance() < 0.2f,
        )
        assertTrue(
            "Light doc tile keeps the approved paper page (luminance > 0.8).",
            ShelfLight.page.luminance() > 0.8f,
        )
        assertTrue(
            "Dark page lines/label must be the muted paper tones, not " +
                "the light page's tan-on-cream pair.",
            ShelfDark.pageLine != ShelfLight.pageLine &&
                ShelfDark.pageInk != ShelfLight.pageInk,
        )
    }

    @Test
    fun docTreatmentBudgetsItsHeight() {
        val source = commonSource()
        assertTrue(
            "CoverArt must take a compact flag for small tiles",
            source.contains("compact: Boolean"),
        )
        assertTrue(
            "FileGlyph must derive compact from the tile size (< 44.dp) " +
                "so the 38dp preview glyph drops the label instead of " +
                "clipping it",
            source.contains("compact = size < 44.dp"),
        )
        assertTrue(
            "Doc lines/label must use the theme page tokens so dark " +
                "mode gets the dark variant",
            source.contains("shelf.pageLine") && source.contains("shelf.pageInk"),
        )
        assertFalse(
            "The light-page ruled-line colour must not be hard-coded " +
                "in CoverArt any more (it ignored the theme)",
            source.contains("Color(0xFFCBB894)"),
        )
    }

    @Test
    fun glyphKindsShareOneOpticalSize() {
        val source = commonSource()
        // Every plain glyph kind in CoverArt renders at 22.dp.
        val glyphSection = source.substringAfter("\"audio\" ->")
        assertTrue(
            "CoverArt glyph kinds must use the unified 22.dp size",
            glyphSection.contains("Modifier.size(22.dp)"),
        )
        assertFalse(
            "No kind glyph may drift back to the old 20.dp size",
            glyphSection.contains("Modifier.size(20.dp)"),
        )
    }

    @Test
    fun folderThumbDarkStripIsAHairline() {
        val source = vaultSource()
        assertTrue(
            "FolderThumb must branch on the dark palette for its strip",
            source.contains("shelf.isDark"),
        )
        assertTrue(
            "The dark strip must be a 1dp hairline, not the 2dp+5dp plank",
            source.contains(".height(1.dp)"),
        )
    }

    @Test
    fun colorSanity() {
        // Trivial anchor so an accidental palette swap (light values in
        // the dark palette) fails loudly somewhere in this suite.
        assertTrue(ShelfLight.page == Color(0xFFFBF7EC))
        assertFalse(ShelfDark.isDark == ShelfLight.isDark)
    }
}
