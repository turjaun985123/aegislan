package com.aegislan.app.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

// ---------------------------------------------------------------------------
// Shelf tokens (design-round3 shelf-v5 prototype CSS, exact hexes) — the
// ONLY hex values in the theme layer. Warm paper light, warm charcoal-brown
// dark; kiln clay is the accent and is for ACTIONS only. No gradients, no
// glass. Status is typography, never colour (user ruling, 2026-12-03).
// ---------------------------------------------------------------------------

// Light — warm paper.
private val BgLight = Color(0xFFF6F0E4) // --bg
private val RailLight = Color(0xFFEFE4C9) // --rail
private val SurfaceLight = Color(0xFFFFFDF7) // --surf
private val Surface2Light = Color(0xFFF1E7CF) // --surf2
private val PageLight = Color(0xFFFBF7EC) // --page (document-page covers)
private val InkLight = Color(0xFF2C1E11) // --ink
private val SoftLight = Color(0xFF5C4630) // --soft
private val MutedLight = Color(0xFF7A6248) // --mut
private val LineLight = Color(0xFFD9C69C) // --line
private val LineSoftLight = Color(0xFFEAE0C6) // --lineSoft (hairlines)
private val AccentLight = Color(0xFFA84A12) // --acc (kiln clay)
private val AccentOnLight = Color(0xFFFFFFFF) // --accInk
private val AccentSoftLight = Color(0xFFF5DCBE) // --accSoft
private val ThumbLineLight = Color(0xFFC9B586) // --thumbLine

// Dark — warm charcoal-brown.
private val BgDark = Color(0xFF1D140D)
private val RailDark = Color(0xFF150E08)
private val SurfaceDark = Color(0xFF2A1D12)
private val Surface2Dark = Color(0xFF3A2917)
private val PageDark = Color(0xFF463218) // dark page tile: deep warm brown (user screenshot 2026-12-03: the bright paper page glared on the dark list; the page treatment is light-mode's, dark gets a dark tile with the glyph in muted paper tones)
private val InkDark = Color(0xFFF7EBD8)
private val SoftDark = Color(0xFFDCC7A8)
private val MutedDark = Color(0xFFBFA27C)
private val LineDark = Color(0xFF543D24)
private val LineSoftDark = Color(0xFF382818)
private val AccentDark = Color(0xFFF0924C)
private val AccentOnDark = Color(0xFF2A1503)
private val AccentSoftDark = Color(0xFF4E3016)
private val ThumbLineDark = Color(0xFF5A422A)

// Muted brick for the error role only (real errors / destructive actions —
// never connection or transfer status, which is always neutral wording).
private val DangerLight = Color(0xFFA33327)
private val DangerDark = Color(0xFFE59A8A)
private val DangerContainerLight = Color(0xFFF3DCCF)
private val DangerOnContainerLight = Color(0xFF6E241B)
private val DangerContainerDark = Color(0xFF4A241C)
private val DangerOnContainerDark = Color(0xFFF3D2C6)

/**
 * Shelf-only tokens that have no Material3 role: the wooden ledge, the
 * docked bar, document-page covers. Read via [MaterialTheme.shelf].
 */
data class ShelfPalette(
    val plank: Color,
    val plankTop: Color,
    val plankEdge: Color,
    val bar: Color,
    val barInk: Color,
    val barHover: Color,
    val soft: Color,
    val page: Color,
    val pageLine: Color,
    val pageInk: Color,
    val thumbLine: Color,
    val rail: Color,
    val isDark: Boolean,
)

internal val ShelfLight = ShelfPalette(
    plank = Color(0xFF8A5A2B), // --plank
    plankTop = Color(0xFFB07C3E), // --plankTop
    plankEdge = Color(0xFF6E4520), // --plankEdge
    bar = Color(0xFF2C1E11), // --bar
    barInk = Color(0xFFF9EFDC), // --barInk
    barHover = Color(0xFF4A3520), // --barHover
    soft = SoftLight,
    page = PageLight,
    pageLine = Color(0xFFCBB894),
    pageInk = Color(0xFF8A6B42),
    thumbLine = ThumbLineLight,
    rail = RailLight,
    isDark = false,
)

internal val ShelfDark = ShelfPalette(
    plank = Color(0xFF0E0805),
    plankTop = Color(0xFF7A4E24),
    plankEdge = Color(0xFF000000),
    bar = Color(0xFFF7EBD8),
    barInk = Color(0xFF2C1E11),
    barHover = Color(0xFFE4CFA6),
    soft = SoftDark,
    page = PageDark,
    pageLine = MutedDark,
    pageInk = SoftDark,
    thumbLine = ThumbLineDark,
    rail = RailDark,
    isDark = true,
)

private val LocalShelfPalette = staticCompositionLocalOf { ShelfLight }

/** Shelf-only tokens (ledge, docked bar, page covers) for the current theme. */
val MaterialTheme.shelf: ShelfPalette
    @Composable
    @ReadOnlyComposable
    get() = LocalShelfPalette.current

internal val LightColors = lightColorScheme(
    primary = AccentLight,
    onPrimary = AccentOnLight,
    primaryContainer = AccentSoftLight,
    onPrimaryContainer = InkLight,
    // Secondary/tertiary are warm neutrals — clay is the only brand colour.
    secondary = SoftLight,
    onSecondary = SurfaceLight,
    secondaryContainer = Surface2Light,
    onSecondaryContainer = InkLight,
    tertiary = SoftLight,
    onTertiary = SurfaceLight,
    tertiaryContainer = Surface2Light,
    onTertiaryContainer = InkLight,
    background = BgLight,
    onBackground = InkLight,
    surface = SurfaceLight,
    onSurface = InkLight,
    surfaceVariant = Surface2Light,
    onSurfaceVariant = MutedLight,
    surfaceContainerLowest = SurfaceLight,
    surfaceContainerLow = RailLight,
    surfaceContainer = Surface2Light,
    surfaceContainerHigh = Surface2Light,
    surfaceContainerHighest = Surface2Light,
    outline = LineLight,
    outlineVariant = LineSoftLight,
    error = DangerLight,
    onError = Color.White,
    errorContainer = DangerContainerLight,
    onErrorContainer = DangerOnContainerLight,
    scrim = Color.Black,
)

internal val DarkColors = darkColorScheme(
    primary = AccentDark,
    onPrimary = AccentOnDark,
    primaryContainer = AccentSoftDark,
    onPrimaryContainer = InkDark,
    secondary = SoftDark,
    onSecondary = BgDark,
    secondaryContainer = Surface2Dark,
    onSecondaryContainer = InkDark,
    tertiary = SoftDark,
    onTertiary = BgDark,
    tertiaryContainer = Surface2Dark,
    onTertiaryContainer = InkDark,
    background = BgDark,
    onBackground = InkDark,
    surface = SurfaceDark,
    onSurface = InkDark,
    surfaceVariant = Surface2Dark,
    onSurfaceVariant = MutedDark,
    surfaceContainerLowest = BgDark,
    surfaceContainerLow = RailDark,
    surfaceContainer = Surface2Dark,
    surfaceContainerHigh = Surface2Dark,
    surfaceContainerHighest = Surface2Dark,
    outline = LineDark,
    outlineVariant = LineSoftDark,
    error = DangerDark,
    onError = Color(0xFF2B0D0A),
    errorContainer = DangerContainerDark,
    onErrorContainer = DangerOnContainerDark,
    scrim = Color.Black,
)

// Shelf type scale: display/headline + folder & server names are Fraunces
// (the serif contract); body/label are Instrument Sans; mono roles set
// PlexMonoFamily at the call site. Sizes unchanged from the previous scale.
private val AegisTypography = Typography(
    displaySmall = TextStyle(
        fontFamily = FrauncesFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 28.sp,
        lineHeight = 34.sp,
    ),
    headlineMedium = TextStyle(
        fontFamily = FrauncesFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 24.sp,
        lineHeight = 30.sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = FrauncesFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
    ),
    titleLarge = TextStyle(
        fontFamily = FrauncesFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
    ),
    titleMedium = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 16.sp,
        lineHeight = 22.sp,
    ),
    titleSmall = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodyLarge = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 18.sp,
    ),
    labelLarge = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.sp,
        lineHeight = 18.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.4.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = InstrumentSansFamily,
        fontWeight = FontWeight.SemiBold,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        letterSpacing = 0.4.sp,
    ),
)

// Shelf radii: covers 8, rows/cards 12–16, pills full.
private val AegisShapes = Shapes(
    extraSmall = RoundedCornerShape(4.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(16.dp),
)

@Composable
fun AegisLanTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    val colors = if (darkTheme) DarkColors else LightColors
    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !darkTheme
                isAppearanceLightNavigationBars = !darkTheme
            }
        }
    }
    CompositionLocalProvider(
        LocalShelfPalette provides if (darkTheme) ShelfDark else ShelfLight,
    ) {
        MaterialTheme(
            colorScheme = colors,
            typography = AegisTypography,
            shapes = AegisShapes,
            content = content,
        )
    }
}
