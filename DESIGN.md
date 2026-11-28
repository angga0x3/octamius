# Design direction

Direction supplied by the owner as a mockup (`lintas · UI mockup v2`). This file records
what that mockup decided, the numbers behind it, and the few places the implementation
deliberately differs.

Dial: **ENERGY 2 / RHYTHM 3 / MOTION 2**.

- ENERGY 2: this is a tool, but it is allowed to have a voice. The serif display type and
  the route map are identity, not decoration.
- RHYTHM 3: the lock screen, the host board, the route map, the plan view and settings do
  not share a layout. A dense list, a drawn map and a two-column form each exist because
  the content needs that shape.
- MOTION 1 is the floor, 2 is what ships: motion only where it explains something. The
  lock screen draws its routes once, on unlock. Nothing loops except a live status dot and
  the dashed connector in a connection plan.

## What this is

An SSH client. The user is already inside a terminal all day; this window is the map of
where they can go, not a dashboard. Every screen answers "which machine, reached how, in
what state". The mockup's one big idea is that **a host is a station on a route, and a
group is a line**, so the product's mental model matches the drawing.

## Identity

- Wordmark: `lintas.` in Instrument Serif italic, dot in the accent colour. Lowercase,
  no caps, never tracked out.
- Display type: the same serif for view titles and host names on the inspector
  (`Semua host`, `prod-web-01`). It marks "where am I" without a breadcrumb.
- The **waypoint tick**: a 2px accent bar that marks the current line in the sidebar, the
  active row, and the active tab. It appears in exactly those three places.
- Route geometry: orthogonal elbows with rounded joins, stations as circles, jump hosts as
  ringed "transit" nodes, the local machine as a square origin. The same geometry appears
  in the lock art, the map, the inspector route and the plan strip, so the visual language
  is one system rather than four drawings.

## Palette

Dark only, for now. A terminal client has a legitimate reason to default to dark (the
terminal is dark), and the mockup commits to it. A light chrome theme is a v1.x item and
is tracked in the roadmap, not silently dropped.

| Token | Value | Role |
|---|---|---|
| `--ink-0` | `#090a08` | app background |
| `--ink-1` | `#0f110e` | stage |
| `--ink-2` | `#151813` | raised surfaces, modals |
| `--ink-3` | `#1c2019` | hover, inputs |
| `--line` / `--line-2` | `#2c3229` / `#1f241d` | 1px separators |
| `--bone` | `#ece8dc` | primary text |
| `--bone-2` | `#b4b1a3` | secondary text |
| `--bone-3` | `#8b897c` | labels, metadata |
| `--acc` | `#d4ff3a` | accent fill, focus, active |
| `--acc-ink` | `#141800` | text on accent |
| `--flare` | `#ff5b24` | production line, destructive, error |
| `--amber` | `#ffb224` | staging line, warning |
| `--cyan` | `#59d8ff` | development line, info |
| `--violet` | `#b59cff` | personal line |

Line colours are semantic, not decorative: they identify groups consistently in the
sidebar, the board, the map and the tab strip. That is why the palette has four hues in
addition to the accent.

### Measured contrast (WCAG 2.1, computed)

| Pair | Ratio | Verdict |
|---|---|---|
| `--bone` on `--ink-1` | 15.49 | AAA |
| `--bone-2` on `--ink-1` | 8.82 | AAA |
| `--bone-3` on `--ink-1` | 5.39 | AA |
| `--bone-3` on `--ink-3` | 4.70 | AA |
| `--acc` on `--ink-1` | 16.41 | AAA |
| `--acc-ink` on `--acc` | 15.65 | AAA |
| `--flare` on `--ink-1` | 6.12 | AA |
| `--amber` on `--ink-1` | 10.52 | AAA |
| `--cyan` on `--ink-1` | 11.47 | AAA |
| `--violet` on `--ink-1` | 8.28 | AAA |

**Deviation from the mockup:** the mockup used `#7b796d` for small mono labels, which
measures 4.33:1 on `--ink-1` and fails AA at the 10px size it is used at. It was raised to
`#8b897c`. `--bone-4` (`#4e4d45`, 2.23:1) is kept but is forbidden for text: it only
draws hairlines and disabled glyphs.

## Typography

| Role | Face | Reason |
|---|---|---|
| UI | Geist | Neutral grotesque with a tight, engineered feel; holds 12.5px list text without looking cramped. |
| Terminal | Geist Mono | Same voice as the UI, unambiguous `0/O` and `1/l`, covers box drawing. User can switch to Cascadia or a Nerd Font. |
| Display | Instrument Serif | High-contrast serif italic at large sizes gives the product a signature the rest of the category does not have. Used only for the wordmark, view titles and host names. |

All three are bundled as woff2 (latin and latin-ext, 148 KB total). Nothing is loaded from
a CDN: the CSP forbids remote origins, and an SSH client must work offline.

## Layout

| Thing | Value |
|---|---|
| Grid | 40px titlebar / 1fr stage / 26px status |
| Sidebar | 232px, collapses to 64px under 860px |
| Inspector | 340px, hides under 1120px |
| Row height (host) | 58px |
| Control height | 32px, 36px for inputs |
| Radius | 7px controls, 12-14px panels, 99px for status chips only |

## Motion

- Routes draw once with a 1.6s dash offset. Ghost traces stay at 16% opacity so the panel
  is never empty while drawing.
- Dashed connectors animate only while a connection plan is open, as a flow indicator.
- Live status dots pulse; nothing else loops.
- `prefers-reduced-motion: reduce` kills all of it.

## Rules

1. Colour never carries meaning alone: every status has a dot plus a word.
2. One screen, one focal point. On the board it is the selected row; on the plan it is the
   route strip; on the lock it is the wordmark.
3. Focus is always visible: 2px accent ring with a 1px ink gap. The password field is the
   one exception, where the underline itself is the affordance.
4. Empty states say what to do next and offer the action inline, no illustration.
5. No dead controls. Anything not built yet is either disabled with a milestone label
   (`M2`, `M3`) or absent.
6. The dot grid appears only inside the map and the lock art, where it reads as chart
   paper for a map. It is never a page background.