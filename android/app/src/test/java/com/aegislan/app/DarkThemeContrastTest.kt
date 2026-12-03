package com.aegislan.app

import androidx.compose.ui.graphics.Color
import com.aegislan.app.ui.theme.DarkColors
import com.aegislan.app.ui.theme.LightColors
import com.aegislan.app.ui.theme.ShelfDark
import com.aegislan.app.ui.theme.ShelfLight
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.pow

/**
 * Dark-mode legibility guard (user report 2026-12-03: "Don't use black
 * font color in dark mode in android apk").
 *
 * Root cause this guards against: v2.2.0's VaultScreen set
 * `Scaffold(containerColor = Color.Transparent)` so the backdrop would
 * show through. A transparent Scaffold container makes
 * `contentColorFor()` return [Color.Unspecified], which silently breaks
 * the LocalContentColor chain for the whole subtree — every bare
 * Text/Icon/ShelfText (file & folder names, the server name, tab
 * headings) then falls back to the platform default, BLACK. Invisible
 * in light mode (black ≈ ink on paper), unreadable in dark mode
 * (black on #1D140D charcoal ≈ 1.16:1). ConnectScreen's root
 * (AuroraBackdrop) provided no content colour at all, same class.
 *
 * Two layers of guard:
 *  1. Contrast: every text-role colour of BOTH schemes must reach
 *     WCAG 4.5:1 against the surfaces it renders on.
 *  2. Chain: the source-level invariants that keep LocalContentColor
 *     flowing — no transparent Scaffold container, and the app backdrop
 *     must provide a content colour.
 */
class DarkThemeContrastTest {

    // --- WCAG contrast math (sRGB relative luminance) -------------------

    private fun luminance(color: Color): Double {
        fun linear(channel: Float): Double {
            val c = channel.toDouble()
            return if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * linear(color.red) +
            0.7152 * linear(color.green) +
            0.0722 * linear(color.blue)
    }

    private fun contrast(foreground: Color, background: Color): Double {
        val lf = luminance(foreground)
        val lb = luminance(background)
        val hi = maxOf(lf, lb)
        val lo = minOf(lf, lb)
        return (hi + 0.05) / (lo + 0.05)
    }

    private fun assertReadable(role: String, fg: Color, bg: Color) {
        val ratio = contrast(fg, bg)
        assertTrue(
            "$role contrast %.2f:1 is below 4.5:1".format(ratio),
            ratio >= 4.5,
        )
    }

    // --- Layer 1: the schemes themselves are legible --------------------

    @Test
    fun darkSchemeTextRolesAreReadableOnDarkSurfaces() {
        val scheme = DarkColors
        assertReadable("dark onBackground/background", scheme.onBackground, scheme.background)
        assertReadable("dark onSurface/surface", scheme.onSurface, scheme.surface)
        assertReadable("dark onSurfaceVariant/background", scheme.onSurfaceVariant, scheme.background)
        assertReadable("dark onSurfaceVariant/surface", scheme.onSurfaceVariant, scheme.surface)
        assertReadable("dark onPrimary/primary", scheme.onPrimary, scheme.primary)
        assertReadable(
            "dark onPrimaryContainer/primaryContainer",
            scheme.onPrimaryContainer,
            scheme.primaryContainer,
        )
        assertReadable(
            "dark onSecondaryContainer/secondaryContainer",
            scheme.onSecondaryContainer,
            scheme.secondaryContainer,
        )
        assertReadable("dark onErrorContainer/errorContainer", scheme.onErrorContainer, scheme.errorContainer)
        // Shelf docked bar: ink on the bar token.
        assertReadable("dark shelf barInk/bar", ShelfDark.barInk, ShelfDark.bar)
        assertReadable("dark shelf soft/background", ShelfDark.soft, scheme.background)
    }

    @Test
    fun lightSchemeTextRolesAreReadableOnLightSurfaces() {
        val scheme = LightColors
        assertReadable("light onBackground/background", scheme.onBackground, scheme.background)
        assertReadable("light onSurface/surface", scheme.onSurface, scheme.surface)
        assertReadable("light onSurfaceVariant/background", scheme.onSurfaceVariant, scheme.background)
        assertReadable("light onSurfaceVariant/surface", scheme.onSurfaceVariant, scheme.surface)
        assertReadable("light onPrimary/primary", scheme.onPrimary, scheme.primary)
        assertReadable(
            "light onPrimaryContainer/primaryContainer",
            scheme.onPrimaryContainer,
            scheme.primaryContainer,
        )
        assertReadable("light shelf barInk/bar", ShelfLight.barInk, ShelfLight.bar)
        assertReadable("light shelf soft/background", ShelfLight.soft, scheme.background)
    }

    @Test
    fun lightSchemeKeyRolesAreUnchanged() {
        // Light mode is user-approved as-is (2026-12-03: "Android app er
        // light mood er design thik ache") — pin its key roles to the
        // exact Shelf v5 tokens so this dark-mode fix (or any future
        // change) cannot silently drift the light theme.
        assertTrue(LightColors.background == Color(0xFFF6F0E4))
        assertTrue(LightColors.surface == Color(0xFFFFFDF7))
        assertTrue(LightColors.onBackground == Color(0xFF2C1E11))
        assertTrue(LightColors.onSurface == Color(0xFF2C1E11))
        assertTrue(LightColors.onSurfaceVariant == Color(0xFF7A6248))
        assertTrue(LightColors.primary == Color(0xFFA84A12))
        assertTrue(LightColors.onPrimary == Color(0xFFFFFFFF))
        assertTrue(ShelfLight.bar == Color(0xFF2C1E11))
        assertTrue(ShelfLight.barInk == Color(0xFFF9EFDC))
        // And the dark roles this fix is about, pinned likewise.
        assertTrue(DarkColors.background == Color(0xFF1D140D))
        assertTrue(DarkColors.onBackground == Color(0xFFF7EBD8))
        assertTrue(DarkColors.onSurface == Color(0xFFF7EBD8))
    }

    // --- Layer 2: the content-colour chain stays intact -----------------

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

    @Test
    fun vaultScaffoldDoesNotBreakContentColorWithTransparentContainer() {
        val source = sourceFile(
            "src/main/java/com/aegislan/app/ui/screens/VaultScreen.kt",
        ).readText()
        assertFalse(
            "VaultScreen Scaffold must not use containerColor = Color.Transparent: " +
                "a transparent container makes contentColorFor() return Unspecified, " +
                "breaking LocalContentColor so bare text renders BLACK in dark mode.",
            source.contains("containerColor = Color.Transparent"),
        )
        // Positive form: the Scaffold must own the theme background, so
        // the primary/name/heading texts the user photographed black —
        // the server name in the plate, every file & folder name,
        // the Downloads/Activity/Settings headings — resolve through
        // LocalContentColor to onBackground, whose contrast against
        // background AND surface is asserted in layer 1 above.
        assertTrue(
            "VaultScreen Scaffold must set containerColor = MaterialTheme.colorScheme.background " +
                "so its subtree's content colour resolves to onBackground.",
            source.contains("containerColor = MaterialTheme.colorScheme.background"),
        )
    }

    @Test
    fun nameAndHeadingRolesResolveToReadableColorsInDarkMode() {
        // What the photographed composables resolve to once the chain is
        // intact: names/headings sit directly on the background (via the
        // Scaffold/backdrop content colour, onBackground) or on cards
        // (Surface content colour, onSurface). Both pairs must be
        // readable in dark mode — this is the exact role that rendered
        // black (1.16:1) in the user's v2.2.0 screenshots.
        assertReadable("dark name/heading onBackground/background", DarkColors.onBackground, DarkColors.background)
        assertReadable("dark name/heading onBackground/surface", DarkColors.onBackground, DarkColors.surface)
        assertReadable("dark card name onSurface/surface", DarkColors.onSurface, DarkColors.surface)
        assertTrue(
            "Dark onBackground must not be a near-black ink",
            luminance(DarkColors.onBackground) > 0.5,
        )
    }

    @Test
    fun backdropProvidesAContentColor() {
        val source = sourceFile(
            "src/main/java/com/aegislan/app/ui/components/Common.kt",
        ).readText()
        assertTrue(
            "AuroraBackdrop must provide LocalContentColor (onBackground) for its " +
                "subtree: screens rooted in it without a Scaffold otherwise inherit " +
                "the platform default content colour, BLACK, in dark mode.",
            source.contains("LocalContentColor provides"),
        )
    }
}
