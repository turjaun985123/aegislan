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
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

// ---------------------------------------------------------------------------
// Aegis Workstation v1 tokens (W1-CONTRACTS-FROZEN §5) — the ONLY hex values
// in the theme layer. Everything else must read MaterialTheme.colorScheme.
// ---------------------------------------------------------------------------

// Single accent.
private val AccentLight = Color(0xFF1B66C9)
private val AccentDark = Color(0xFF7FB3EC)
private val AccentOnDark = Color(0xFF0B1522)

// Surfaces / text / borders.
private val BgLight = Color(0xFFF7F8FA)
private val BgDark = Color(0xFF10151C)
private val SurfaceLight = Color(0xFFFFFFFF)
private val SurfaceDark = Color(0xFF171E27)
private val Surface2Light = Color(0xFFEEF1F5)
private val Surface2Dark = Color(0xFF1F2833)
private val BorderLight = Color(0xFFD6DBE3)
private val BorderDark = Color(0xFF2E3947)
private val OutlineLight = Color(0xFFAEB8C6)
private val OutlineDark = Color(0xFF475668)
private val TextLight = Color(0xFF17202B)
private val TextDark = Color(0xFFEDF1F6)
private val TextVariantLight = Color(0xFF3D4A5C)
private val TextVariantDark = Color(0xFFC3CEDA)

// Semantic danger (status only).
private val DangerLight = Color(0xFFB42318)
private val DangerDark = Color(0xFFF0857A)

// Accent containers (opaque tints of the single accent).
private val AccentContainerLight = Color(0xFFDCE9F8)
private val AccentOnContainerLight = Color(0xFF0B3D78)
private val AccentContainerDark = Color(0xFF173A5E)
private val AccentOnContainerDark = Color(0xFFCFE4FA)

// Danger containers (opaque).
private val DangerContainerLight = Color(0xFFFDECEA)
private val DangerOnContainerLight = Color(0xFF7A1A12)
private val DangerContainerDark = Color(0xFF4A1D18)
private val DangerOnContainerDark = Color(0xFFFFD9D3)

// ---------------------------------------------------------------------------
// Legacy exported names — retained ONLY because out-of-scope callers (screens
// owned by other W7 seats) still import them. `Teal` now aliases the single
// accent; the rest are the file-kind / status icon palette, which §5 keeps
// icon-only. New code must use MaterialTheme.colorScheme instead.
// ---------------------------------------------------------------------------
val Teal = AccentLight
val Cyan = Color(0xFF026AA2)
val Violet = Color(0xFF6941C6)
val Amber = Color(0xFFB54708)
val Rose = DangerLight
val Mint = Color(0xFF067647)
val IconNeutral = Color(0xFF667085)

private val LightColors = lightColorScheme(
    primary = AccentLight,
    onPrimary = Color.White,
    primaryContainer = AccentContainerLight,
    onPrimaryContainer = AccentOnContainerLight,
    // Secondary/tertiary are neutrals — the accent is the only brand color.
    secondary = TextVariantLight,
    onSecondary = Color.White,
    secondaryContainer = Surface2Light,
    onSecondaryContainer = TextLight,
    tertiary = TextVariantLight,
    onTertiary = Color.White,
    tertiaryContainer = Surface2Light,
    onTertiaryContainer = TextLight,
    background = BgLight,
    onBackground = TextLight,
    surface = SurfaceLight,
    onSurface = TextLight,
    surfaceVariant = Surface2Light,
    onSurfaceVariant = TextVariantLight,
    surfaceContainerLowest = SurfaceLight,
    surfaceContainerLow = SurfaceLight,
    surfaceContainer = Surface2Light,
    surfaceContainerHigh = Surface2Light,
    surfaceContainerHighest = Surface2Light,
    outline = OutlineLight,
    outlineVariant = BorderLight,
    error = DangerLight,
    onError = Color.White,
    errorContainer = DangerContainerLight,
    onErrorContainer = DangerOnContainerLight,
    scrim = Color.Black,
)

private val DarkColors = darkColorScheme(
    primary = AccentDark,
    onPrimary = AccentOnDark,
    primaryContainer = AccentContainerDark,
    onPrimaryContainer = AccentOnContainerDark,
    secondary = TextVariantDark,
    onSecondary = BgDark,
    secondaryContainer = Surface2Dark,
    onSecondaryContainer = TextDark,
    tertiary = TextVariantDark,
    onTertiary = BgDark,
    tertiaryContainer = Surface2Dark,
    onTertiaryContainer = TextDark,
    background = BgDark,
    onBackground = TextDark,
    surface = SurfaceDark,
    onSurface = TextDark,
    surfaceVariant = Surface2Dark,
    onSurfaceVariant = TextVariantDark,
    surfaceContainerLowest = BgDark,
    surfaceContainerLow = SurfaceDark,
    surfaceContainer = Surface2Dark,
    surfaceContainerHigh = Surface2Dark,
    surfaceContainerHighest = Surface2Dark,
    outline = OutlineDark,
    outlineVariant = BorderDark,
    error = DangerDark,
    onError = Color(0xFF2B0D0A),
    errorContainer = DangerContainerDark,
    onErrorContainer = DangerOnContainerDark,
    scrim = Color.Black,
)

// Token type scale (§5): display 28 / title 24·20·16 / body 14 / body-sm 13 /
// caption 12 / label 11, weights 400/600/700 only, system font stack.
private val AegisTypography = Typography(
    displaySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 28.sp,
        lineHeight = 34.sp,
    ),
    headlineMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 24.sp,
        lineHeight = 30.sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
    ),
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 20.sp,
        lineHeight = 26.sp,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 16.sp,
        lineHeight = 22.sp,
    ),
    titleSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodyLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 18.sp,
    ),
    labelLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.sp,
        lineHeight = 18.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 12.sp,
        lineHeight = 16.sp,
        letterSpacing = 0.4.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        letterSpacing = 0.4.sp,
    ),
)

// Token radii (§5): 4 / 8 / 12 / 16.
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
    MaterialTheme(
        colorScheme = colors,
        typography = AegisTypography,
        shapes = AegisShapes,
        content = content,
    )
}
