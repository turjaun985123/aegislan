package com.aegislan.app.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Android
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.Audiotrack
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Movie
import androidx.compose.material.icons.rounded.PictureAsPdf
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.aegislan.app.ui.theme.Amber
import com.aegislan.app.ui.theme.Cyan
import com.aegislan.app.ui.theme.Ink
import com.aegislan.app.ui.theme.Ink2
import com.aegislan.app.ui.theme.Mint
import com.aegislan.app.ui.theme.Rose
import com.aegislan.app.ui.theme.Teal
import com.aegislan.app.ui.theme.Violet
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Layered radial gradients over the ink base. Drawn on a Canvas rather than
 * using blur so it stays smooth on API 26 without RenderEffect.
 */
@Composable
fun AuroraBackdrop(
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    val dark = isSystemInDarkTheme()
    val base = if (dark) Ink else Color(0xFFF2F5FB)
    Box(
        modifier
            .fillMaxSize()
            .background(base),
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val w = size.width
            val h = size.height
            drawRect(
                Brush.verticalGradient(
                    listOf(
                        if (dark) Ink2 else Color(0xFFF7FAFF),
                        base,
                        if (dark) Color(0xFF070B14) else Color(0xFFE9EFF9),
                    ),
                ),
            )
            fun orb(cx: Float, cy: Float, radius: Float, color: Color) {
                drawCircle(
                    brush = Brush.radialGradient(
                        colors = listOf(color.copy(alpha = color.alpha), Color.Transparent),
                        center = Offset(cx, cy),
                        radius = radius,
                    ),
                    radius = radius,
                    center = Offset(cx, cy),
                )
            }
            orb(w * 0.08f, h * 0.02f, w * 0.72f, Teal.copy(alpha = if (dark) 0.18f else 0.14f))
            orb(w * 0.98f, h * 0.22f, w * 0.66f, Cyan.copy(alpha = if (dark) 0.13f else 0.10f))
            orb(w * 0.55f, h * 0.92f, w * 0.78f, Violet.copy(alpha = if (dark) 0.12f else 0.08f))
            if (dark) {
                drawCircle(
                    brush = Brush.radialGradient(
                        listOf(Color.White.copy(alpha = 0.03f), Color.Transparent),
                        center = Offset(w * 0.7f, h * 0.6f),
                        radius = w * 0.5f,
                    ),
                    radius = w * 0.5f,
                    center = Offset(w * 0.7f, h * 0.6f),
                )
            }
        }
        content()
    }
}

@Composable
fun GlassCard(
    modifier: Modifier = Modifier,
    padding: Dp = 18.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    val dark = isSystemInDarkTheme()
    Column(
        modifier
            .clip(RoundedCornerShape(24.dp))
            .background(if (dark) Color(0xD90C1424) else Color(0xF2FFFFFF))
            .border(
                1.dp,
                if (dark) Color(0x1FFFFFFF) else Color(0xFFDCE3EE),
                RoundedCornerShape(24.dp),
            )
            .padding(padding),
        content = content,
    )
}

@Composable
fun BrandMark(size: Dp = 40.dp, modifier: Modifier = Modifier) {
    Canvas(modifier.size(size)) {
        val s = this.size.minDimension
        val shield = Path().apply {
            moveTo(s * 0.50f, s * 0.08f)
            lineTo(s * 0.86f, s * 0.22f)
            lineTo(s * 0.86f, s * 0.51f)
            cubicTo(s * 0.86f, s * 0.73f, s * 0.70f, s * 0.87f, s * 0.50f, s * 0.94f)
            cubicTo(s * 0.30f, s * 0.87f, s * 0.14f, s * 0.73f, s * 0.14f, s * 0.51f)
            lineTo(s * 0.14f, s * 0.22f)
            close()
        }
        drawPath(
            path = shield,
            brush = Brush.linearGradient(
                listOf(Teal, Cyan, Violet),
                start = Offset(0f, 0f),
                end = Offset(s, s),
            ),
            style = Stroke(
                width = s * 0.055f,
                cap = StrokeCap.Round,
                join = StrokeJoin.Round,
            ),
        )
        drawLine(
            color = Cyan,
            start = Offset(s * 0.50f, s * 0.36f),
            end = Offset(s * 0.50f, s * 0.50f),
            strokeWidth = s * 0.055f,
            cap = StrokeCap.Round,
        )
        drawCircle(color = Cyan, radius = s * 0.058f, center = Offset(s * 0.50f, s * 0.58f))
    }
}

@Composable
fun ModePill(label: String, tone: Color, modifier: Modifier = Modifier) {
    Row(
        modifier
            .clip(RoundedCornerShape(99.dp))
            .background(tone.copy(alpha = 0.12f))
            .border(1.dp, tone.copy(alpha = 0.30f), RoundedCornerShape(99.dp))
            .padding(horizontal = 9.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(tone),
        )
        Spacer(Modifier.width(6.dp))
        Text(
            label,
            color = tone,
            fontSize = 10.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = 0.4.sp,
            maxLines = 1,
        )
    }
}

@Composable
fun StatTile(
    label: String,
    value: String,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        Text(
            value,
            style = MaterialTheme.typography.titleLarge,
            color = tint,
            maxLines = 1,
        )
        Spacer(Modifier.height(2.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
        )
    }
}

fun fileIcon(kind: String): Pair<ImageVector, Color> = when (kind) {
    "folder" -> Icons.Rounded.Folder to Amber
    "image" -> Icons.Rounded.Image to Violet
    "video" -> Icons.Rounded.Movie to Rose
    "audio" -> Icons.Rounded.Audiotrack to Mint
    "pdf" -> Icons.Rounded.PictureAsPdf to Rose
    "archive" -> Icons.Rounded.Archive to Amber
    "apk" -> Icons.Rounded.Android to Mint
    "code" -> Icons.Rounded.Code to Cyan
    "text" -> Icons.Rounded.Description to Teal
    else -> Icons.Rounded.InsertDriveFile to Color(0xFF8FA3BF)
}

@Composable
fun FileGlyph(kind: String, size: Dp = 40.dp) {
    val (icon, tint) = fileIcon(kind)
    Box(
        Modifier
            .size(size)
            .clip(RoundedCornerShape(size * 0.32f))
            .background(tint.copy(alpha = 0.12f))
            .border(1.dp, tint.copy(alpha = 0.18f), RoundedCornerShape(size * 0.32f)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon,
            contentDescription = null,
            tint = tint,
            modifier = Modifier.size(size * 0.50f),
        )
    }
}

@Composable
fun KeyValueRow(label: String, value: String, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.Top,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.width(16.dp))
        Text(
            value,
            style = MaterialTheme.typography.bodySmall,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface,
        )
    }
}

fun formatBytes(bytes: Long): String {
    if (bytes < 0L) return "—"
    if (bytes < 1024L) return "$bytes B"
    val units = arrayOf("KB", "MB", "GB", "TB")
    var value = bytes.toDouble() / 1024.0
    var index = 0
    while (value >= 1024.0 && index < units.lastIndex) {
        value /= 1024.0
        index++
    }
    val pattern = when {
        value >= 100.0 -> "%.0f %s"
        value >= 10.0 -> "%.1f %s"
        else -> "%.2f %s"
    }
    return String.format(Locale.US, pattern, value, units[index])
}

fun formatRelative(epochMs: Long): String {
    if (epochMs <= 0L) return "—"
    val diff = System.currentTimeMillis() - epochMs
    return when {
        diff < 45_000L -> "just now"
        diff < 3_600_000L -> "${diff / 60_000L}m ago"
        diff < 86_400_000L -> "${diff / 3_600_000L}h ago"
        diff < 7L * 86_400_000L -> "${diff / 86_400_000L}d ago"
        else -> SimpleDateFormat("d MMM yyyy", Locale.getDefault()).format(Date(epochMs))
    }
}

fun formatClock(iso: String): String {
    return if (iso.length >= 19 && iso[10] == 'T') iso.substring(11, 19) else iso.takeLast(8)
}

fun modeTone(mode: String): Color = when (mode) {
    "read-only" -> Cyan
    "locked" -> Violet
    "open-rw" -> Amber
    else -> Teal
}

fun modeLabel(mode: String): String = when (mode) {
    "balanced" -> "Balanced"
    "read-only" -> "Read only"
    "locked" -> "Locked"
    "open-rw" -> "Open"
    else -> mode.replaceFirstChar { it.uppercase() }
}
