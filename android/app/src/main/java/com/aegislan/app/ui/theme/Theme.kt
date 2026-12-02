package com.aegislan.app.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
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

val Teal = Color(0xFF5EEAD4)
val Cyan = Color(0xFF38BDF8)
val Violet = Color(0xFFA78BFA)
val Amber = Color(0xFFFBBF24)
val Rose = Color(0xFFFB7185)
val Mint = Color(0xFF34D399)
val Ink = Color(0xFF060910)
val Ink2 = Color(0xFF080D17)
val SurfaceInk = Color(0xFF0C1424)
val SurfaceInk2 = Color(0xFF111C30)
val TextBright = Color(0xFFE9EEFB)
val TextSoft = Color(0xFFB6C3D8)
val TextMuted = Color(0xFF7F8EA8)
val Line = Color(0xFF22304A)

private val DarkColors = darkColorScheme(
    primary = Teal,
    onPrimary = Color(0xFF03110F),
    primaryContainer = Color(0xFF0D3B38),
    onPrimaryContainer = Color(0xFFB8FFF3),
    secondary = Cyan,
    onSecondary = Color(0xFF03111C),
    secondaryContainer = Color(0xFF0B3048),
    onSecondaryContainer = Color(0xFFC9EDFF),
    tertiary = Violet,
    onTertiary = Color(0xFF120A24),
    tertiaryContainer = Color(0xFF2B1E4A),
    onTertiaryContainer = Color(0xFFE6DDFF),
    background = Ink,
    onBackground = TextBright,
    surface = SurfaceInk,
    onSurface = TextBright,
    surfaceVariant = SurfaceInk2,
    onSurfaceVariant = TextSoft,
    outline = Line,
    outlineVariant = Color(0xFF17233A),
    error = Rose,
    onError = Color(0xFF1D0509),
    errorContainer = Color(0xFF4A101B),
    onErrorContainer = Color(0xFFFFD9DF),
)

private val LightColors = lightColorScheme(
    primary = Color(0xFF0D9488),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFC8FFF6),
    onPrimaryContainer = Color(0xFF003731),
    secondary = Color(0xFF0284C7),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFD7F0FF),
    onSecondaryContainer = Color(0xFF00243A),
    tertiary = Color(0xFF7C3AED),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFEDE4FF),
    onTertiaryContainer = Color(0xFF210B4A),
    background = Color(0xFFF2F5FB),
    onBackground = Color(0xFF0C1424),
    surface = Color(0xFFFFFFFF),
    onSurface = Color(0xFF0C1424),
    surfaceVariant = Color(0xFFE8EDF6),
    onSurfaceVariant = Color(0xFF33415A),
    outline = Color(0xFFC3CDDD),
    outlineVariant = Color(0xFFDCE3EE),
    error = Color(0xFFE11D48),
    onError = Color.White,
)

private val AegisTypography = Typography(
    displaySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 38.sp,
        lineHeight = 42.sp,
        letterSpacing = (-1.2).sp,
    ),
    headlineMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 27.sp,
        lineHeight = 32.sp,
        letterSpacing = (-0.7).sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 22.sp,
        lineHeight = 27.sp,
        letterSpacing = (-0.4).sp,
    ),
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 18.sp,
        lineHeight = 23.sp,
        letterSpacing = (-0.2).sp,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 15.sp,
        lineHeight = 20.sp,
    ),
    bodyLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 15.sp,
        lineHeight = 22.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 13.sp,
        lineHeight = 19.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Normal,
        fontSize = 11.5.sp,
        lineHeight = 16.sp,
    ),
    labelLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 13.sp,
        letterSpacing = 0.2.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 11.sp,
        letterSpacing = 0.5.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Bold,
        fontSize = 9.5.sp,
        letterSpacing = 1.3.sp,
    ),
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
        shapes = androidx.compose.material3.Shapes(
            extraSmall = androidx.compose.foundation.shape.RoundedCornerShape(8.dp),
            small = androidx.compose.foundation.shape.RoundedCornerShape(12.dp),
            medium = androidx.compose.foundation.shape.RoundedCornerShape(16.dp),
            large = androidx.compose.foundation.shape.RoundedCornerShape(22.dp),
            extraLarge = androidx.compose.foundation.shape.RoundedCornerShape(28.dp),
        ),
        content = content,
    )
}
