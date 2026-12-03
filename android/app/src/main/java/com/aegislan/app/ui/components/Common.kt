package com.aegislan.app.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.aegislan.app.ui.theme.FrauncesFamily
import com.aegislan.app.ui.theme.shelf
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Plain full-screen container on the theme background. Name/signature kept
 * for existing screens; Shelf has no gradients, glass or glows — every
 * surface is fully opaque warm paper / charcoal.
 */
@Composable
fun AuroraBackdrop(
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    // The backdrop owns the content colour for its whole subtree: a plain
    // Box provides none, so bare Text/Icon underneath would fall back to
    // the platform default content colour — BLACK — unreadable on the
    // dark charcoal background (user report, 2026-12-03; guarded by
    // DarkThemeContrastTest). Screens that root here without their own
    // Surface/Scaffold (Connect, Splash) depend on this provider. In
    // light mode it provides the theme's own ink — no visual change.
    CompositionLocalProvider(
        LocalContentColor provides MaterialTheme.colorScheme.onBackground,
    ) {
        Box(
            modifier
                .fillMaxSize()
                .background(MaterialTheme.colorScheme.background),
            content = content,
        )
    }
}

/**
 * Flat Shelf card: opaque theme surface, 1dp outlineVariant border, 12dp
 * radius. Name/signature kept for existing screens.
 */
@Composable
fun GlassCard(
    modifier: Modifier = Modifier,
    padding: Dp = 18.dp,
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(
            Modifier.padding(padding),
            content = content,
        )
    }
}

/**
 * The wooden ledge from the Shelf prototype: a plankTop highlight strip
 * over a plank body, with a soft plankEdge shadow line underneath. Folder
 * covers and the server plate sit on it.
 */
@Composable
fun Ledge(modifier: Modifier = Modifier) {
    val shelf = MaterialTheme.shelf
    Column(modifier) {
        Box(
            Modifier
                .fillMaxWidth()
                .height(3.dp)
                .background(shelf.plankTop),
        )
        Box(
            Modifier
                .fillMaxWidth()
                .height(8.dp)
                .background(shelf.plank),
        )
        Box(
            Modifier
                .fillMaxWidth()
                .height(5.dp)
                .background(shelf.plankEdge.copy(alpha = 0.28f)),
        )
    }
}

@Composable
fun BrandMark(size: Dp = 40.dp, modifier: Modifier = Modifier) {
    // Shelf wordmark glyph: three book spines standing on a plank, drawn in
    // clay + ink + muted — flat shapes only, no shield, no gradient.
    val clay = MaterialTheme.colorScheme.primary
    val ink = MaterialTheme.colorScheme.onBackground
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val plank = MaterialTheme.shelf.plankTop
    Canvas(modifier.size(size)) {
        val s = this.size.minDimension
        val baseY = s * 0.80f
        fun book(x: Float, w: Float, h: Float, color: Color) {
            drawRoundRect(
                color = color,
                topLeft = Offset(x, baseY - h),
                size = Size(w, h),
                cornerRadius = CornerRadius(s * 0.03f, s * 0.03f),
            )
        }
        book(s * 0.16f, s * 0.17f, s * 0.52f, clay)
        book(s * 0.37f, s * 0.17f, s * 0.64f, ink)
        book(s * 0.58f, s * 0.17f, s * 0.44f, muted)
        // The plank the books stand on.
        drawRoundRect(
            color = plank,
            topLeft = Offset(s * 0.08f, baseY),
            size = Size(s * 0.84f, s * 0.09f),
            cornerRadius = CornerRadius(s * 0.04f, s * 0.04f),
        )
    }
}

/**
 * Server mode as typography (user ruling: status is wording, never colour).
 * The old coloured dot-pill is gone; a mode is just a quiet label.
 */
@Composable
fun ModeTag(label: String, modifier: Modifier = Modifier) {
    Text(
        label,
        modifier = modifier,
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
    )
}

@Composable
fun StatTile(
    label: String,
    value: String,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        Text(
            value,
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onSurface,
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

/**
 * Per-kind cover treatment from the Shelf prototype, drawn flat in warm
 * neutrals with clay reserved for cover-art details (a document's title
 * bar, a waveform, a box band) — never for status. [label] is the file
 * extension or initial used by the box/apk treatments.
 */
@Composable
fun CoverArt(
    kind: String,
    label: String? = null,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    val shelf = MaterialTheme.shelf
    val ink = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val soft = shelf.soft
    val clay = MaterialTheme.colorScheme.primary
    Box(
        modifier
            .background(
                when (kind) {
                    "text", "code", "pdf" -> shelf.page
                    "apk" -> MaterialTheme.colorScheme.primaryContainer
                    else -> MaterialTheme.colorScheme.surfaceVariant
                },
            ),
        contentAlignment = Alignment.Center,
    ) {
        when (kind) {
            "text", "code", "pdf" -> Column(
                Modifier
                    .fillMaxSize()
                    .padding(horizontal = 9.dp, vertical = 6.dp),
            ) {
                // Document page: clay title bar, then ruled lines, then
                // the extension label at the foot. The whole treatment is
                // budgeted to fit its tile (user screenshot, 2026-12-03:
                // the page overflowed the tile and the MD/KTS label was
                // half-clipped): bar 4 + gap 4 + three 3dp lines with
                // 3dp gaps = 23dp, label ≈11dp, padding 12dp → 46dp
                // total, inside the 52dp list tile with the weight
                // spacer absorbing the slack. In dark mode the tile is
                // the dark page colour and the lines/label switch to the
                // muted paper tones (shelf.pageLine / pageInk) — the
                // bright paper page is a light-mode treatment only.
                // Compact tiles (<44dp) drop the label and one line:
                // an 8sp label is unreadable at that size anyway.
                Box(
                    Modifier
                        .fillMaxWidth(0.55f)
                        .height(4.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(clay),
                )
                Spacer(Modifier.height(4.dp))
                val lineFracs = if (compact) listOf(1f, 0.78f) else listOf(1f, 0.78f, 0.9f)
                lineFracs.forEachIndexed { i, frac ->
                    Box(
                        Modifier
                            .fillMaxWidth(frac)
                            .height(3.dp)
                            .clip(RoundedCornerShape(2.dp))
                            .background(shelf.pageLine),
                    )
                    if (i < lineFracs.lastIndex) Spacer(Modifier.height(3.dp))
                }
                Spacer(Modifier.weight(1f))
                if (!compact && !label.isNullOrBlank()) {
                    Text(
                        label.uppercase(),
                        fontSize = 8.sp,
                        lineHeight = 10.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = 0.8.sp,
                        color = shelf.pageInk,
                        maxLines = 1,
                    )
                }
            }
            "audio" -> Row(
                Modifier
                    .fillMaxSize()
                    .padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.5.dp),
            ) {
                // Waveform bars in clay — cover art, not a status.
                listOf(0.35f, 0.6f, 0.9f, 0.5f, 0.75f, 0.4f).forEach { frac ->
                    Box(
                        Modifier
                            .weight(1f)
                            .fillMaxSize(),
                        contentAlignment = Alignment.Center,
                    ) {
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .height(28.dp * frac + 4.dp)
                                .clip(RoundedCornerShape(2.dp))
                                .background(clay),
                        )
                    }
                }
            }
            "archive" -> Column(Modifier.fillMaxSize()) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(10.dp)
                        .background(clay),
                )
                Box(
                    Modifier.fillMaxSize(),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        (label ?: "ZIP").uppercase().take(4),
                        fontSize = 9.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = 0.7.sp,
                        color = soft,
                        maxLines = 1,
                    )
                }
            }
            "apk" -> Text(
                (label?.firstOrNull()?.uppercase() ?: "A"),
                fontFamily = FrauncesFamily,
                fontWeight = FontWeight.SemiBold,
                fontSize = 20.sp,
                color = clay,
                maxLines = 1,
            )
            "video" -> Icon(
                Icons.Rounded.PlayArrow,
                contentDescription = null,
                tint = ink,
                modifier = Modifier.size(22.dp),
            )
            // One optical size for every glyph kind (user screenshot,
            // 2026-12-03: folder, generic-file and page treatments all
            // sat at different scales in identical tiles). 22dp matches
            // the video play glyph, previously the largest.
            "image" -> Icon(
                Icons.Rounded.Image,
                contentDescription = null,
                tint = muted,
                modifier = Modifier.size(22.dp),
            )
            "folder" -> Icon(
                Icons.Rounded.Folder,
                contentDescription = null,
                tint = soft,
                modifier = Modifier.size(22.dp),
            )
            else -> Icon(
                Icons.Rounded.InsertDriveFile,
                contentDescription = null,
                tint = muted,
                modifier = Modifier.size(22.dp),
            )
        }
    }
}

/** Small square cover used in file rows and the preview header. */
@Composable
fun FileGlyph(kind: String, size: Dp = 40.dp, label: String? = null) {
    CoverArt(
        kind = kind,
        label = label,
        // Below 44dp the full document treatment cannot fit (see
        // CoverArt): compact drops the extension label and one line.
        compact = size < 44.dp,
        modifier = Modifier
            .size(size)
            .clip(RoundedCornerShape(size * 0.18f))
            .border(1.dp, MaterialTheme.shelf.thumbLine, RoundedCornerShape(size * 0.18f)),
    )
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

fun modeLabel(mode: String): String = when (mode) {
    "balanced" -> "Balanced"
    "read-only" -> "Read only"
    "locked" -> "Locked"
    "open-rw" -> "Open"
    else -> mode.replaceFirstChar { it.uppercase() }
}
