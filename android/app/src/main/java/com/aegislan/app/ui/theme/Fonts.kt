package com.aegislan.app.ui.theme

import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import com.aegislan.app.R

// ---------------------------------------------------------------------------
// Shelf embedded type (SHELF-V5.md §8). All faces are static TTF instances in
// res/font/, OFL 1.1 (licences in assets/licenses/). No downloadable fonts:
// a LAN product must work offline and off-Play.
// ---------------------------------------------------------------------------

/** Display / serif voice: screen titles, folder & server names, wordmark. */
val FrauncesFamily = FontFamily(
    Font(R.font.fraunces_500, FontWeight.Medium),
    Font(R.font.fraunces_600, FontWeight.SemiBold),
    Font(R.font.fraunces_500_italic, FontWeight.Medium, FontStyle.Italic),
)

/** UI / body voice: everything that is not display or mono. */
val InstrumentSansFamily = FontFamily(
    Font(R.font.instrument_sans_400, FontWeight.Normal),
    Font(R.font.instrument_sans_500, FontWeight.Medium),
    Font(R.font.instrument_sans_600, FontWeight.SemiBold),
    Font(R.font.instrument_sans_700, FontWeight.Bold),
)

/** Bengali voice (SHELF-V5.md §5): Hind Siliguri 400/500. */
val HindSiliguriFamily = FontFamily(
    Font(R.font.hind_siliguri_400, FontWeight.Normal),
    Font(R.font.hind_siliguri_500, FontWeight.Medium),
)

/** Mono voice: server addresses and the PIN boxes. Single weight, no XML. */
val PlexMonoFamily = FontFamily(
    Font(R.font.ibm_plex_mono_400, FontWeight.Normal),
)

/**
 * True when [text] contains any codepoint in the Bengali block
 * U+0980–U+09FE. Pure function — unit-tested in ShelfTextTest.
 */
fun containsBengali(text: CharSequence): Boolean =
    text.any { it in '\u0980'..'\u09FE' }

/**
 * Shelf's text primitive (SHELF-V5.md §8.3). Compose FontFamily has no
 * per-script fallback, so the text layer does it: when the string carries
 * Bengali codepoints the whole run renders in Hind Siliguri (a clean sans
 * at the same weight beats an OS-chosen mismatched fallback); otherwise the
 * caller's style family stands. Use for user-content strings — file and
 * folder names, server names — anywhere Bengali may appear.
 */
@Composable
fun ShelfText(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    style: TextStyle = LocalTextStyle.current,
    fontWeight: FontWeight? = null,
    textAlign: TextAlign? = null,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Clip,
) {
    val effectiveStyle = if (containsBengali(text)) {
        style.copy(fontFamily = HindSiliguriFamily)
    } else {
        style
    }
    Text(
        text = text,
        modifier = modifier,
        color = color,
        style = effectiveStyle,
        fontWeight = fontWeight,
        textAlign = textAlign,
        maxLines = maxLines,
        overflow = overflow,
    )
}
