# Desktop GUI design system (Shelf component kit)

The desktop GUI (`aegislan --gui`, egui/eframe) is built from ONE
reusable component kit, introduced in v2.6.0 after the v2.5.x GUI —
stock egui widgets with a palette wash — read as too plain. The kit
is the desktop expression of the same Shelf language as the web UI
and the Android app.

## Where things live

| Piece | File |
|---|---|
| Design tokens (palette, spacing, radii, shadow, type roles) | `server-rs/src/gui/theme.rs` |
| Components (the kit) | `server-rs/src/gui/widgets.rs` |
| Screens (composition only) | `server-rs/src/gui/mod.rs` |
| Controllers (state, no visuals) | `server-rs/src/gui/hostctl.rs`, `connect.rs` |
| Mark + QR rendering | `server-rs/src/gui/icon.rs` |

## The rule

**Screens compose components; components own visuals; tokens own
constants.**

- `mod.rs` (the screens) contains **no raw colour values and no
  ad-hoc widget styling** — a CI grep guard fails the build if a
  colour literal appears there. Anything visual a screen needs is
  a component call or a `theme::` text helper.
- A visual constant (colour, spacing, radius) exists exactly once,
  in `theme.rs`. Component states (hover / press / disabled /
  focus) are defined exactly once, in `widgets.rs`.
- New UI = a new composition of existing components. If a screen
  genuinely needs a new visual, it becomes a new component in the
  kit first — never an inline one-off.

## Tokens

- **Palette** — paper `#F6F0E4` (page ground), card `#FFFDF8`,
  field `#FFFEFA`, inset `#EFE7D3`; ink `#1D140D`, muted `#7A6A58`,
  hairline `#E0D3BC`, hover `#EFE5CF`; clay `#A84A12` (actions and
  focus ONLY — hover `#B8561B`, press `#8F3D0D`, bright `#F0924C`
  is a logo colour, not a state), cream `#F7EBD8`, tan `#BFA27C`.
- **Spacing scale** — 4 / 8 / 12 / 16 / 24 / 32 (`SPACE_XS..XXL`).
- **Radii** — cards 14, buttons 10, fields 10, chips 8.
- **Elevation** — one soft warm card shadow (`card_shadow()`).
- **Type roles** — Fraunces (`theme::display`) for headings, server
  names and the wordmark; Instrument Sans for body/UI
  (`body`/`strong`); IBM Plex Mono (`mono`) for addresses, PINs,
  numbers and log lines. Fonts are the Android app's own embedded
  TTFs (OFL), installed by `theme::apply`.
- **Status** is wording + typography (`StatusLine`), never
  traffic-light dots or coloured status words — the standing Shelf
  rule on every surface.

## Component inventory (`widgets.rs`)

| Component | What it is |
|---|---|
| AppShell (in `mod.rs` update) | Paper header band: shelf-bars logo texture, Fraunces wordmark, version, SegmentedControl |
| `card` | The one raised surface: card fill, hairline, card shadow, radius 14, 16 padding |
| `section_title` | Small-caps muted card section label |
| `page_header` | Fraunces page title + muted intro |
| `primary_button` | Clay fill, cream text; hover/press clay shades; disabled = inset + muted |
| `secondary_button` | Surface fill, hairline border; hover wash, press inset |
| `small_button` | The inline variant (Copy, Search…) |
| `danger_button` | Stop: clay outline on surface, thickens on hover |
| `field_label` + `text_input` / `text_field` | Label above; surface fill, hairline, clay focus ring drawn on focus; hint + error slots; password/mono/width/enabled options |
| `status_line` | Strong state word + muted detail — typographic status |
| `pin_display` | The pairing PIN in mono digit boxes, wider gap after the third digit (mirrors Android) |
| `qr_plate` | Pairing QR on a true-white plate, hairline, caption under |
| `notice_card` | Inline info/outcome: surface, hairline, clay "!" marker, ink text (the Android error-card treatment) |
| `list_row` + `row_separator` | Full-width hoverable row (whole row is the click target) with hairlines between rows |
| `empty_state` | Fraunces title + muted body + optional action |
| `log_pane` | Audit lines in a mono inset well, sticks to the newest line |
| `segmented` | Host \| Connect switch: inset track, selected segment an ink pill with paper text |
| `logo_medallion` | The header's shelf-bars mark; in the Rich variant it sits on a card plate ringed in clay |

Component visuals that a design variant moves (card depth, button
gradient, PIN box treatment, header band, rhythm) are read from
`theme::Params` — see "Design variants" below.

Buttons are painted by the kit itself, not `egui::Button`: a stock
Button given a custom fill loses all hover/press feedback (its fill
overrides the state visuals), so `shelf_button` paints idle /
hovered / pressed / disabled from the tokens directly.

## Design variants (round 2 — pick pending)

The v2.6.0 look was judged "still needs improvement", so round 2
renders three candidate parameter sets for a screenshot pick
before anything ships. The switch is the env var
`AEGISLAN_GUI_VARIANT`:

| Value | Name | What moves |
|---|---|---|
| unset / anything else | **Current** | The shipped v2.6.0 look, unchanged |
| `A` / `rich` | **Shelf Rich** | Header plate: logo medallion (card plate, clay ring) + 30px wordmark + rule under the header; cards two-layer (deeper shadow + inner top highlight, 20 padding); section titles gain a small clay rule; primary button gets a subtle vertical clay gradient and a deeper press; PIN boxes taller (58) with an inset line; QR plate carries the shelf-bars mark under the code; log pane on a deeper paper tone; section gaps loosen to 24 |
| `B` / `bold` | **Shelf Bold** | Header band inverts to ink (paper subtitle, bright-clay wordmark); type +2 headings / +1 body; chunkier components (button radius 12, height 44, taller fields); segmented = ink pill on a paper track; cards flat (no shadow) with stronger 1.5px hairlines; PIN boxes ink-outlined |
| `C` / `airy` | **Shelf Airy** | Whitespace up (section gaps 32, card padding 24, page margins 32); softer hairlines; cards faded toward paper; smaller headings (22); slimmer primary (34); header shrinks to one quiet row (28px mark, 20px wordmark, no version line); log pane fades to the paper tone |

A variant is **only** a `theme::Params` value (`theme.rs`):
components read the parameters they need, screens never branch on
the variant, and the palette stays the approved Shelf language in
all four. Captures of all four looks are produced by the
`gui-variants.yml` workflow (Xvfb, same pipeline as below) and
kept with the goal's design files. The switch is a review tool,
not a user setting; whichever look is picked will be folded back
into the default tokens when it ships.

## CI screenshot hook

So the design can be *seen* in CI (Xvfb renders in the Linux job,
uploaded as the `gui-screenshots` artifact), the GUI honours one
env var, inert in normal use:

- `AEGISLAN_GUI_CAPTURE=host` — start hosting the working directory
  on the first frame (Host tab, live PIN/QR/log).
- `AEGISLAN_GUI_CAPTURE=connect` — open on the Connect tab and run
  one LAN discovery search.

It changes no CLI behaviour and no server behaviour; it only
pre-drives the same buttons a user would press.
