# Embedded fonts

AegisLAN embeds its fonts in both clients. No font is ever loaded from
a CDN or any external origin; the web CSP stays `font-src 'self'`.

All four families are licensed under the SIL Open Font License 1.1.
The full licence text for each family ships with the fonts:

- Web: `server/web/fonts/licenses/` (embedded in the server binary and
  served under `/assets/fonts/licenses/`)
- Android: `android/app/src/main/assets/licenses/`

| Family | Role | Version | Source |
| --- | --- | --- | --- |
| Fraunces | Display serif (titles, folder/cover names, server name, connect/empty headlines) | 1.000 (variable, `opsz`+`wght`; web ships the variable WOFF2, Android ships instanced 500/600/500-italic statics) | google/fonts (official) |
| Instrument Sans | UI and body text | 1.000 (variable 400–700; Android ships instanced 400/500/600/700 statics) | google/fonts (official) |
| IBM Plex Mono | Server addresses, PIN boxes, log mono | 2.3 (Regular) | google/fonts (official) |
| Hind Siliguri | Bengali fallback (file/folder names and any Bengali UI runs) | 1.001 (400/500) | google/fonts (official) |

## Sizes

- Web: 309,888 B across 7 WOFF2 faces. A Latin-only page loads
  ≈ 264 KB (Hind Siliguri's 46 KB is gated behind
  `unicode-range: U+0980–09FE` and downloads only when Bengali text is
  present). Fraunces + Instrument Sans are preloaded.
- Android: 500,540 B across 10 static TTFs in `res/font/`.

## Fallback order

Fraunces / Instrument Sans → Hind Siliguri → system fonts. Bengali
glyphs do not exist in Fraunces or Instrument Sans, so Bengali runs
always resolve to Hind Siliguri (on Android, the `ShelfText` wrapper
in `ui/theme/Fonts.kt` performs the switch explicitly).
