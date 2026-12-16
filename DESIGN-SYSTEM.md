# Almanac's design system

How Almanac looks, on the website and in the app, in light and dark. The CSS that uses these values
is `site/styles.css` and `app/src/styles.css`; this file is what a SwiftUI or Jetpack Compose theme
should copy.

## The idea

White and airy, a friendly rounded sans, and one green from the app icon. What makes it Almanac's
own is the packs: each one has its own soft color and glyph, like the spines on a shelf, and that
color follows the pack everywhere it appears: the site's shelf, the Libraries page, the download
bar. The same colors mark the kinds of step the assistant takes in a chat, so a search is always
blue and reading a passage is always green.

The website can be bold: big type, colored cards, the pack shelf beside the headline. The app is
used for long sessions, so it's calmer and denser: the same colors appear only as small badges,
tiles and highlights, on white.

## Color

### Base

| Token | Light | Dark | Used for |
|---|---|---|---|
| `bg` | `#FFFFFF` | `#14171C` | Window and page background |
| `bg-side` | `#F5F6F8` | `#101317` | App sidebar |
| `bg-tint` (site `paper-2`) | `#F6F7F9` | `#191D23` | Alternate site sections, notes |
| `bg-raised` (site `card`) | `#FFFFFF` | `#1D2128` (site `#1E2229`) | Cards, composer, menus |
| `bg-sunk` | `#F3F4F7` (site `#F0F2F5`) | `#191D23` (site `#23272F`) | Table heads, code, fact pills, wells |
| `bg-hover` | `#1B2230` at 5% | `#EEF0F4` at 5% | Hovered rows and buttons |
| `bg-active` | `#1B2230` at 8% | `#EEF0F4` at 9% | Pressed rows |
| `text` | `#1B2230` | `#EEF0F4` | Body text, headings |
| `text-soft` | `#465063` | `#C5CAD4` | Secondary text, descriptions |
| `muted` | `#5F6779` | `#9AA1B0` | Labels, metadata, captions |
| `faint` | `#959CAC` | `#687082` | Placeholders and decoration only, never for reading |
| `border` | `#E6E8EE` | `#2A2F38` | Card outlines, dividers |
| `border-strong` | `#D3D8E1` | `#3A414D` | Inputs, secondary buttons |

### Accent: the icon's green

| Token | Light | Dark | Used for |
|---|---|---|---|
| `accent` | `#12805C` | `#4CCF98` | Primary buttons, toggles on, progress, focus ring |
| `accent-hover` | `#0E6E4F` | `#66D9A9` | Primary button hover |
| `on-accent` | `#FFFFFF` | `#0A1A12` | Text and icons on `accent` |
| `accent-soft` | `#E1F4EA` | `#173027` | Your messages, the selected chat, sources, kicker pills |
| `accent-ink` | `#0F6E50` | `#6FD9AB` | Links and text on `accent-soft` |
| `stage` (site) | `#E6F4EC` | `#17241F` | The panel behind the site's main screenshot |

### Status

| Token | Light | Dark |
|---|---|---|
| `danger` | `#B42318` | `#FF8A80` |
| `danger-soft` | `#FDECEA` | `#3A1F22` |
| `on-danger` | `#FFFFFF` | `#2A0D0A` |
| `warn` | `#8A5A00` | `#F0C05A` |
| `warn-soft` | `#FFF4D6` | `#362C14` |
| `ok` | same as `accent` | same as `accent` |

### Pack colors

Each pack has a soft tile color and an ink for its glyph and name. Match a pack by its slug (a
prefix match covers the sizes: `wikipedia-lite`, `textbooks-full`).

| Pack (slug) | Glyph | Tile light | Ink light | Tile dark | Ink dark |
|---|---|---|---|---|---|
| Survival (`survival`) | compass | `#FFE4CB` | `#8A4100` | `#3A2717` | `#FFC48E` |
| Medical (`medical`) | cross | `#FFDFE3` | `#A01F39` | `#3D2026` | `#FFA5B2` |
| Home, repair and off-grid (`home-repair`) | wrench | `#FFF0BD` | `#6E4E00` | `#383015` | `#F5D270` |
| Food and homesteading (`food`) | leaf | `#DCF1CF` | `#2D6816` | `#213320` | `#A6DD8B` |
| Flying (`flying`) | paper plane | `#D8E8FF` | `#1A56A0` | `#1B2A40` | `#9CC4FF` |
| Law and money (`law-money`) | scales | `#EBE2FF` | `#5532A3` | `#2A2342` | `#C3B2FF` |
| Travel and languages (`travel`) | globe | `#D2F1EC` | `#0C645B` | `#15332F` | `#85DCCF` |
| Textbooks (`textbooks*`) | open book | `#FFE2F0` | `#94215F` | `#3A1F2E` | `#FFA6CF` |
| Dictionary (`dictionary`) | "Aa" | `#E0E5FF` | `#34439F` | `#20264A` | `#AAB6FF` |
| Wikipedia (`wikipedia*`) | closed book | `#EFE9E0` | `#5A4A33` | `#322B22` | `#E3CFAE` |
| Developer docs (`developer-docs`) | `</>` | `#E6E9EF` | `#343B48` | `#262A32` | `#C9CED8` |
| A library of your own files | folder | `accent-soft` | `accent-ink` | `accent-soft` | `accent-ink` |
| Almanac's notes | bookmark | `bg-sunk` | `text-soft` | `bg-sunk` | `text-soft` |
| A pack not listed here | closed book | `bg-sunk` | `text-soft` | `bg-sunk` | `text-soft` |

A new pack gets the next unused hue, at the same lightness: tile around 92–95% lightness in light
mode and 15–20% in dark, ink dark enough (light) or light enough (dark) for 4.5:1 on its tile.

### Step colors in a chat

The round badge beside each step the assistant takes reuses the pack colors:

| Steps | Tools | Colors |
|---|---|---|
| Looking things up | `search_library`, `grep`, `list_files` | Flying (blue) |
| Reading | `read_passage`, `read_file` | Food (green) |
| Changing files | `write_file`, `edit_file` | Home (yellow) |
| Running a program | `run_command` | Law (violet) |
| Remembering | `remember`, `forget` | Textbooks (pink) |
| Anything else | | `bg-sunk` with `muted` |
| A step that failed | | `danger-soft` with `danger` |

### Contrast

Every text pair above meets WCAG AA (4.5:1) in both themes; the tightest are `on-accent` on
`accent` in light (4.9:1) and `muted` on `bg-sunk` (5.1:1). Pack inks on their tiles
run from 5.7:1 to 9.3:1. `faint` (2.8:1 light, 3.6:1 dark) is for placeholders and decoration only.
Never put `muted` text on a pack tile; use the pack's ink.

## Type

One family: **Figtree**, a rounded geometric sans, for everything except code.

| | |
|---|---|
| Font | Figtree, by Erik Kennedy |
| Source | <https://github.com/erikdkennedy/figtree>, pinned to commit `032dfa7fe219ef3a02890d6d3add84eacc9aebfe` |
| License | SIL Open Font License 1.1, Copyright 2022 The Figtree Project Authors |
| Files | `Figtree-Variable.woff2` (27,676 bytes) and `Figtree-Italic-Variable.woff2` (28,272 bytes), variable weight 300–900, with `Figtree-OFL.txt`; in `app/src/fonts/` (bundled by Vite, so the app works offline) and `site/fonts/` |
| Weights used | 400, 500, 600, 700 |

Both load with `font-display: swap`. If the font is missing, the stacks fall back to Avenir Next
on a Mac, Segoe UI on Windows and Ubuntu or Cantarell on Linux. The phone apps should bundle
Figtree too, rather than load it from a server.

CSS stack: `"Figtree", "Avenir Next", Avenir, system-ui, -apple-system, BlinkMacSystemFont,
"Segoe UI Variable Text", "Segoe UI", Ubuntu, Cantarell, "Noto Sans", "Helvetica Neue", sans-serif`.
Code: `ui-monospace, "SF Mono", Menlo, Consolas, "Cascadia Mono", "DejaVu Sans Mono", monospace`.

Headings are bold with slightly tight tracking; text is regular. Sentence case everywhere: no
all-caps labels, no letter-spaced small caps.

### Site scale

| Role | Size | Weight | Tracking | Line height |
|---|---|---|---|---|
| Hero headline | 41.6–73.6 px (`clamp(2.6rem, 5.8vw, 4.6rem)`) | 700 | −0.03em | 1.04 |
| Section headline | 32–49.6 px | 700 | −0.025em | 1.08 |
| Card title | 17.6–21.6 px | 700 | −0.015em | 1.15 |
| Lede | 17.6–19.2 px | 400 | 0 | 1.6 |
| Body | 17 px | 400 | 0 | 1.6 |
| Kicker pill, buttons | 15–16 px | 600 | 0 | 1.2–1.35 |
| Caption, metadata | 13.6–14.4 px | 400–500 | 0 | 1.5 |

### App scale

| Role | Size | Weight | Notes |
|---|---|---|---|
| Page title (Libraries, Settings, Welcome) | 26 px | 700 | −0.02em |
| Brand in the sidebar | 17 px | 700 | −0.01em, moon glyph in `accent` |
| Section title, settings group | 15–16 px | 700 | |
| Answer text | 15 px | 400 | line height 1.65 |
| Composer text | 15 px | 400 | |
| UI text, chat list | 14 px | 400; 600 for the selected chat | line height 1.5 |
| Small text, tool steps, chips | 12.5–13 px | 400–500 | |
| Group labels ("Previous 7 days") | 12 px | 600 | `muted` |
| Code | 12.5–13 px mono | 400 | |

## Shape

Rounded and soft, never sharp. Pills for anything you press or that labels something.

| Token | Value | Used for |
|---|---|---|
| `radius-pill` | 999 (fully round) | Buttons, chips, kicker and fact pills, segmented controls, the model pill, progress bars |
| `radius-sm` | 10 | Inputs, selects, sidebar rows, code blocks |
| `radius` | 12 (site 14) | Tables, sources, approvals, error boxes, pack tiles in the app |
| `radius-lg` | 18 (site 22) | Cards, tool groups, FAQ items |
| `radius-xl` | 20–22 | Composer (22), modals (20), site pack covers (20) |
| Your message | 20, 20, 6, 20 | Top-left, top-right, bottom-right, bottom-left: a speech bubble from the right |

Borders are 1 px (`border`); inputs and secondary buttons use `border-strong`, 1.5 px on the site.

## Spacing

A 4 px grid. App: 4, 6, 8, 10, 12, 14, 16, 18, 24, 28, 40. Rows in the sidebar are 32 px high;
buttons 34 px (small 28 px); the composer's chips 28 px; send button 32 px round. Site: cards pad
24 px, gaps between cards 16 px, sections 64–112 px apart, content up to 1152 px wide with 20–40 px
gutters.

## Elevation

Mostly flat: cards are outlined, not shadowed. Shadows only where something floats.

| | Light | Dark |
|---|---|---|
| Composer, selected segment | `0 1 2 #1B2230/5%`, `0 6 18 −8 #1B2230/14%` | `0 1 2 #000/30%`, `0 6 18 −8 #000/50%` |
| Modal, toast | `0 16 48 −12 #1B2230/28%` | `0 16 48 −12 #000/70%` |
| Site screenshot | `0 1 2 #1B2230/5%`, `0 18 40 −18 #1B2230/25%` | `0 1 2 #000/35%`, `0 18 40 −18 #000/75%` |

## Components

- **Primary button**: pill, `accent` fill, `on-accent` text, 600 weight; hover `accent-hover`.
- **Secondary button**: pill, `bg-raised` fill, `border-strong` outline, `text`; hover `bg-sunk`.
- **Ghost and icon buttons**: no fill until hover (`bg-hover`); icon buttons are round.
- **Danger button**: pill, `danger` fill, `on-danger` text. Danger links are `danger` text.
- **Kicker** (site): a pill in `accent-soft` with `accent-ink` text, above each section headline.
- **Your message**: `accent-soft` bubble with `text`, right-aligned, up to 82% wide.
- **Tool steps**: one outlined card (`radius-lg`) per group of steps, rows divided by `border`. Each row
  starts with a 26 px round badge in the step's color holding a 14 px line glyph; the result line
  is indented to the text (36 px).
- **Approval**: inside the step, a `radius` card tinted `accent-soft` (or `danger-soft` for a risky
  command) with the command in a code block and pill buttons.
- **Sources**: a `radius` card in `accent-soft` with `accent-ink` text and a book glyph, sized to its
  text, at the end of the answer.
- **Tables in answers**: outlined, `radius` corners, head row in `bg-sunk` at 600 weight, rows divided
  by `border`, no vertical rules.
- **Composer**: `bg-raised`, `border-strong`, 22 px corners, soft shadow; its focus border turns green.
  Mode menu and folder chip are 28 px pills; the send button is a 32 px green circle.
- **Selected row** (chat list, sidebar navigation): `accent-soft` fill, 600 weight, `text` color.
- **Pack tile**: a 40 px square with 12 px corners in the pack's tile color and its 20 px glyph in
  the pack's ink, left of the pack's name. The pack's download bar uses the pack's ink.
- **Site pack cover**: the same pair, larger: 20 px corners, glyph top-left, name and size at the
  bottom.
- **Segmented control**: pill track in `bg-sunk`; the chosen segment is a `bg-raised` pill with the
  small shadow.
- **Toggle**: 30 × 18 track, `border-strong` off, `accent` on, white thumb.
- **Focus**: a 2 px `accent` ring, 2–3 px outside the element, on everything focusable.

## Icons

Line icons on a 24 px grid, 1.8–2 px strokes, round caps and joins, no fills. Pack glyphs use the
same style; their paths are in `site/index.html` (the sprite) and in `app/src/styles.css`
(`--glyph`). The app icon, the crescent and two stars on the green gradient, stays as it is: its
green (`#3A7D69` to `#1D4A3E`) sits in the same family as `accent`.

## Motion

Quick and quiet: 120–200 ms, ease-out, for hover colors, toggles, the composer's focus, menus and
toasts (a short rise and fade). Nothing bounces or loops except the spinner and the "thinking"
shimmer. With reduced motion turned on, every transition and animation is effectively instant
(`prefers-reduced-motion`; `accessibilityReduceMotion` in SwiftUI; the animator scale in Android).

## In SwiftUI

```swift
import SwiftUI

extension Color {
    /// A color with a light and a dark value.
    init(light: UInt32, dark: UInt32) {
        self.init(UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) })
    }
}

extension UIColor {
    convenience init(hex: UInt32) {
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }
}

enum Almanac {
    static let bg = Color(light: 0xFFFFFF, dark: 0x14171C)
    static let side = Color(light: 0xF5F6F8, dark: 0x101317)
    static let raised = Color(light: 0xFFFFFF, dark: 0x1D2128)
    static let sunk = Color(light: 0xF3F4F7, dark: 0x191D23)
    static let text = Color(light: 0x1B2230, dark: 0xEEF0F4)
    static let textSoft = Color(light: 0x465063, dark: 0xC5CAD4)
    static let muted = Color(light: 0x5F6779, dark: 0x9AA1B0)
    static let border = Color(light: 0xE6E8EE, dark: 0x2A2F38)
    static let borderStrong = Color(light: 0xD3D8E1, dark: 0x3A414D)
    static let accent = Color(light: 0x12805C, dark: 0x4CCF98)
    static let onAccent = Color(light: 0xFFFFFF, dark: 0x0A1A12)
    static let accentSoft = Color(light: 0xE1F4EA, dark: 0x173027)
    static let accentInk = Color(light: 0x0F6E50, dark: 0x6FD9AB)
    static let danger = Color(light: 0xB42318, dark: 0xFF8A80)

    /// Tile and ink for a pack, by slug.
    static func pack(_ slug: String) -> (tile: Color, ink: Color) {
        switch slug {
        case "survival": return (Color(light: 0xFFE4CB, dark: 0x3A2717), Color(light: 0x8A4100, dark: 0xFFC48E))
        case "medical": return (Color(light: 0xFFDFE3, dark: 0x3D2026), Color(light: 0xA01F39, dark: 0xFFA5B2))
        case "home-repair": return (Color(light: 0xFFF0BD, dark: 0x383015), Color(light: 0x6E4E00, dark: 0xF5D270))
        case "food": return (Color(light: 0xDCF1CF, dark: 0x213320), Color(light: 0x2D6816, dark: 0xA6DD8B))
        case "flying": return (Color(light: 0xD8E8FF, dark: 0x1B2A40), Color(light: 0x1A56A0, dark: 0x9CC4FF))
        case "law-money": return (Color(light: 0xEBE2FF, dark: 0x2A2342), Color(light: 0x5532A3, dark: 0xC3B2FF))
        case "travel": return (Color(light: 0xD2F1EC, dark: 0x15332F), Color(light: 0x0C645B, dark: 0x85DCCF))
        case "dictionary": return (Color(light: 0xE0E5FF, dark: 0x20264A), Color(light: 0x34439F, dark: 0xAAB6FF))
        case "developer-docs": return (Color(light: 0xE6E9EF, dark: 0x262A32), Color(light: 0x343B48, dark: 0xC9CED8))
        case let s where s.hasPrefix("textbooks"): return (Color(light: 0xFFE2F0, dark: 0x3A1F2E), Color(light: 0x94215F, dark: 0xFFA6CF))
        case let s where s.hasPrefix("wikipedia"): return (Color(light: 0xEFE9E0, dark: 0x322B22), Color(light: 0x5A4A33, dark: 0xE3CFAE))
        default: return (sunk, textSoft)
        }
    }
}
```

Type: bundle Figtree's TTFs and use `Font.custom("Figtree", size:relativeTo:)` so Dynamic Type still
scales it; `Font.system(.body, design: .rounded)` is the closest system match if it's missing.
Shapes: `Capsule()` for buttons and chips, `RoundedRectangle(cornerRadius: 18, style: .continuous)`
for cards, `UnevenRoundedRectangle(topLeadingRadius: 20, bottomLeadingRadius: 20,
bottomTrailingRadius: 6, topTrailingRadius: 20)` for your messages. Tint the app with
`.tint(Almanac.accent)`.

## In Jetpack Compose

```kotlin
val AlmanacLight = lightColorScheme(
    primary = Color(0xFF12805C), onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFE1F4EA), onPrimaryContainer = Color(0xFF0F6E50),
    background = Color(0xFFFFFFFF), onBackground = Color(0xFF1B2230),
    surface = Color(0xFFFFFFFF), onSurface = Color(0xFF1B2230),
    surfaceVariant = Color(0xFFF3F4F7), onSurfaceVariant = Color(0xFF5F6779),
    surfaceContainerLow = Color(0xFFF5F6F8),
    outline = Color(0xFFD3D8E1), outlineVariant = Color(0xFFE6E8EE),
    error = Color(0xFFB42318), onError = Color(0xFFFFFFFF),
    errorContainer = Color(0xFFFDECEA), onErrorContainer = Color(0xFFB42318),
)

val AlmanacDark = darkColorScheme(
    primary = Color(0xFF4CCF98), onPrimary = Color(0xFF0A1A12),
    primaryContainer = Color(0xFF173027), onPrimaryContainer = Color(0xFF6FD9AB),
    background = Color(0xFF14171C), onBackground = Color(0xFFEEF0F4),
    surface = Color(0xFF1D2128), onSurface = Color(0xFFEEF0F4),
    surfaceVariant = Color(0xFF191D23), onSurfaceVariant = Color(0xFF9AA1B0),
    surfaceContainerLow = Color(0xFF101317),
    outline = Color(0xFF3A414D), outlineVariant = Color(0xFF2A2F38),
    error = Color(0xFFFF8A80), onError = Color(0xFF2A0D0A),
    errorContainer = Color(0xFF3A1F22), onErrorContainer = Color(0xFFFF8A80),
)

val AlmanacShapes = Shapes(
    extraSmall = RoundedCornerShape(10.dp), small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(12.dp), large = RoundedCornerShape(18.dp),
    extraLarge = RoundedCornerShape(22.dp),
)
// Buttons and chips: CircleShape / RoundedCornerShape(50). Your messages:
// RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomEnd = 6.dp, bottomStart = 20.dp).

data class PackColors(val tile: Color, val ink: Color)
// Same table as above: pack("survival", dark) returns PackColors(Color(0xFF3A2717), Color(0xFFFFC48E)), and so on.
```

Type: put Figtree's TTFs in `res/font/` and build a `FontFamily` with weights 400, 500, 600 and 700;
fall back to `FontFamily.Default` if it's missing. Map the app scale to `Typography`:
`headlineSmall` 26 sp/700, `titleMedium` 16 sp/700, `bodyLarge` 15 sp/400 (answers), `bodyMedium`
14 sp/400, `labelMedium` 12.5 sp/500, `labelSmall` 12 sp/600.
