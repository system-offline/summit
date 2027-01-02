# Summit Design Language: Carbon Graphite + Seiko 5 GMT

Summit's macOS Perform and Studio design system is built for dimly lit DJ booths and long prep sessions. All shared tokens live in `mac/Sources/SummitUI/Tokens.swift` and `mac/Sources/SummitUI/Typography.swift`; Perform-specific deck, waveform, and cue colors live in `mac/Sources/Summit/Perform/WaveRenderer.swift` (`PerformColors`).

## Principles

1. **Dark booth legibility.** Neutral matte carbon blacks and dark greys (`#0E0E10`–`#27272C`) remove blue cast and glare while keeping small print legible (`Tokens.faint` `#7B7B83` on `Tokens.bg`).
2. **Flat structure, zero card bloat.** Regions are separated by 1 px hairlines (`Tokens.line` / `Tokens.lineSoft`) or spacing—never nested cards, heavy bevels, or decorative glass.
3. **Color carries meaning.** Neutral graphite frames the workspace; dual-hue Seiko 5 GMT accents distinguish primary control (**Cobalt**) from creative/discovery (**Amethyst**), while audio data carries waveforms, `A–H` hot cues, and live status.
4. **Still at rest, alive when playing.** No ambient animations or decorative neon glow. Motion only reflects playback, live metering, or direct user input.
5. **Hardware-first progressive disclosure.** `EXT MIXER` is the default performance view; software mixer and prep controls stay out of the way until switched to `INT MIXER`.

## Brand & App Icon (Jog-Dial Summit)

- **Emblem:** A machined XDJ/CDJ jog-wheel bezel with Seiko 5 GMT **Cobalt** (`#6C8FF5`, upper-right arc) and **Amethyst** (`#B07CE8`, lower-left arc) accents, a 12-o'clock cue tick, an inner platter ring, and a razor-sharp mitered twin-peak monogram on a matte Carbon Graphite chassis (`#18181C` → `#0A0A0C`).
- **Source & outputs:** Generated at 4× supersampling by `scripts/make_icon.py` (`uv run --with pillow scripts/make_icon.py`), writing:
  - macOS icon: `mac/Resources/icon.png` (bundled into `AppIcon.icns` by `mac/scripts/bundle.sh`).
  - Android adaptive launcher layers: `android/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png` and `ic_launcher_monochrome.png` over `ic_bg` (`#0E0E10` in `android/app/src/main/res/values/themes.xml`).
- **In-app sidebar mark:** `ShellSidebar.swift` renders a matching 18×18 pt vector emblem paired with a flat `Michroma` `SUMMIT` wordmark (zero neon drop-shadow glow).

## Palette (`Tokens` / `NSTokens`)

### Surfaces & Dividers

| Token | Value | Role |
|---|---|---|
| `Tokens.bg` | `#0E0E10` | Primary window background (soft carbon black) |
| `Tokens.panel` | `#151518` | Sidebars, header strips, docked panels |
| `Tokens.raised` | `#1E1E22` | Popovers, menus, sheets |
| `Tokens.raised2` | `#27272C` | Elevated popover/control states |
| `Tokens.surface` | `rgba(24, 24, 28, 0.90)` | Translucent overlays |
| `Tokens.menuBg` | `rgba(20, 20, 24, 0.97)` | Context menus |
| `Tokens.mapBg` | `#0A0A0C` | Map canvas background |
| `Tokens.labelBg` | `rgba(15, 15, 18, 0.88)` | Map / overlay labels |
| `Tokens.line` | `rgba(255, 255, 255, 0.13)` | 1 px structural hairline dividers |
| `Tokens.lineSoft` | `rgba(255, 255, 255, 0.06)` | 1 px row and inner separators |

### Text & Semantic Accents

| Token | Value | Role |
|---|---|---|
| `Tokens.hi` | `#ECECEF` | Screen titles, active/playing track, focused controls |
| `Tokens.text` | `#D4D4D8` | Primary body copy and table rows |
| `Tokens.muted` | `#A5A5AD` | Secondary labels, inactive icons, section captions |
| `Tokens.faint` | `#7B7B83` | Tertiary text, counts, placeholders |
| `Tokens.ink` | `#0E0E10` | Dark foreground text on bright fills |
| `Tokens.tube` | `#E2E2E6` | Outline button chrome, active readouts, focus |
| `Tokens.cobaltWash` / `cobaltFill` / `cobaltText` | `#3D63D8` (16%) / `#3B5FD4` / `#6C8FF5` | Primary interactive role (`sign`, `accent`, active nav, focus, links) |
| `Tokens.amethystWash` / `amethystFill` / `amethystText` | `#8F4EC6` (18%) / `#8B4EC7` / `#B07CE8` | Secondary/creative/discovery role (`violet`, smart tags, filters, harmonic highlights) |
| `Tokens.cyan` | `#72B6CC` | Steel teal: tempo / BPM / quantize supporting accent |
| `Tokens.green` | `#4CC38A` | Emerald: booth telemetry (PLAY, SYNC, DB Ready) |
| `Tokens.danger` / `Tokens.like` | `#DC4C5E` | Crimson: REC, errors, destructive actions, liked heart |
| `Tokens.caution` | `#E0A045` | Amber: CUE, warnings, needs attention |
| `Tokens.hover` | `rgba(255, 255, 255, 0.05)` | Neutral hover wash |
| `Tokens.selection` | `rgba(61, 99, 216, 0.18)` | Selected rows and active segmented fills |

## Typography (`SummitFonts` / `Typo`)

Bundled fonts are registered at launch via `SummitFonts.register()` (falling back to macOS SF system fonts when unavailable). AppKit views use `Typo.nsBody`, `Typo.nsMono`, `Typo.nsLabel`, and `Typo.nsDisplay` to match SwiftUI rendering and optical sizing.

| Style | Font | Default Size | Use |
|---|---|---|---|
| `Typo.body` | Inter (variable) | 12.5 pt (small: 11 pt) | Track titles, table rows, descriptions, settings |
| `Typo.mono` | Inter (`.monospacedDigit()`) | 11.5 pt | Tabular numerals for BPM, elapsed/remaining time, tempo %, dB, MIDI bytes |
| `Typo.label` | Exo 2 Semibold, uppercase, tracked `1.0–2.2` | 9–11 pt | Section headers, buttons, segmented controls, badges |
| `Typo.display` | Michroma | 18 pt (compact for deck numerals) | Screen titles and deck identity numerals (`1`–`4`) |

## Geometry & Layout

- **Corners:** Sharp `0 px` corners on panes, deck rows, waveforms, tables, and structural splits. Small interactive controls (buttons, segmented toggles, search boxes, chips, popovers) use a minimal `Tokens.radius` (`3 pt`) or `Tokens.radiusLarge` (`4 pt`).
- **Dividers:** 1 px `Hairline` (`1 / displayScale`) in `Tokens.line` for region boundaries and `Tokens.lineSoft` for list rows.
- **Spacing grid:** 4 pt base (`s1 = 4`, `s2 = 8`, `s3 = 12`, `s4 = 16`, `s6 = 24`, `s8 = 32`).
- **Standard dimensions:** `topBarHeight = 44`, `playerBarHeight = 64`, `rowHeight = 26`, `sidebarWidth = 200`.

## Perform Visual Hierarchy (3 Tiers)

1. **Tier 1 — Live Performance (glanceable in <200 ms):** Scrolling beatgrid waveforms, playhead alignment, ON AIR / playing indicator, deck identity (`1`–`4`), live BPM, and remaining time (turns `Tokens.danger` under 30 s).
2. **Tier 2 — Active Deck & Browsing:** Track title/artist, Camelot key, full-track overview with cue/loop markers, `A–H` hot cue pads, compact transport (`CUE`, `PLAY`, `SYNC`, `MASTER`, `KEY LOCK`), signal bar, and the track browser with green harmonic/BPM match rows.
3. **Tier 3 — Prep & Diagnostics:** Extended metadata columns, audio fidelity telemetry, controller MIDI mapping table, and software mixer controls when external hardware is in use.

## Deck Identity (`1–4`), Waveforms & Cues

### Numbered Decks (`1–4`)

Summit uses numbered decks **`1`, `2`, `3`, `4`** everywhere (`PerformModel.deckCounts = [2, 4]`, formatted via `performDeckLetter(_:)`), matching club CDJ/XDJ numbering across decks, mixer channels, crossfader (`1` / `2`), browser load badges, and controller mapping (`1 2` / `3 4`).

| Deck | Hex | Color |
|---|---|---|
| Deck `1` | `#7CC8FF` | Cyan |
| Deck `2` | `#6FFFE0` | Green |
| Deck `3` | `#A48BFF` | Violet |
| Deck `4` | `#FFB86B` | Amber |

### Waveforms (`WaveRenderer.swift`)

Rendered in Metal with saturated Rekordbox-inspired band colors (no pastel wash):

- **Blended RGB (default):** Crimson bass `(0.95, 0.14, 0.10)`, saturated green mids `(0.10, 0.82, 0.24)`, royal-blue highs `(0.08, 0.44, 1.00)`.
- **3-Band Layered (color-vision-friendly):** Deep blue bass `(0.06, 0.34, 1.00)`, amber mids `(1.00, 0.50, 0.05)`, white highs `(0.96, 0.98, 1.00)`.
- **Cue Point Marker:** Yellow `#FFD84D` (`PerformColors.cue`).

### Hot Cue Palette (`A–H`, `PerformColors.pads`)

Follows Rekordbox's Colorful `A–H` pad mapping:

| Pad | Hex | Color | Pad | Hex | Color |
|---|---|---|---|---|---|
| `A` | `#E6487E` | Pink | `E` | `#32C458` | Green |
| `B` | `#32A6EA` | Sky Blue | `F` | `#EB7C2A` | Orange |
| `C` | `#8ED628` | Lime | `G` | `#28C4C4` | Cyan |
| `D` | `#9E60EA` | Purple | `H` | `#E8C828` | Yellow |

## Progressive Disclosure: `EXT MIXER` vs `INT MIXER`

Defined in `mac/Sources/Summit/Perform/PerformFocus.swift`:

- **`EXT MIXER` (default in the shipped app):** Built for external hardware mixers and controllers (e.g., XDJ-AZ, CDJs). Folds away the software mixer column, tempo sliders, and redundant software controls so scrolling beatgrid lanes, full-width overviews, compact transport + `A–H` hot cues, 10-segment signal bars, and the track browser get maximum screen space.
- **`INT MIXER` (`⌥⌘C`):** Mac-only prep and testing view. Restores the software mixer (HI/MID/LOW EQ or isolator, FILTER/COLOR knob, trim, channel faders, MIX/CUE meters, `1`/`2` crossfader, MASTER/PHONES/CUE MIX, Blend/Split), tempo faders, loops/beat jump, and Beat FX strip.
- **Mix Focus (`⌥⌘F`) & Browse (`Space`):** Session toggles that hide the app sidebar (keeping a compact 5-row browser under the lanes) or expand the track browser to full height for hunting requests without affecting audio output.

## Motion & Live Rendering

- **Transitions:** `Tokens.quick` (`easeOut`, 120 ms) for hover/active states; `Tokens.smooth` (spring, response `0.28`, damping `0.9`) for segmented indicator glides.
- **Live sinks:** Waveforms (Metal), level meters, knobs, faders, and live readouts draw directly on AppKit/Metal frame ticks without triggering SwiftUI view-tree rebuilds.
