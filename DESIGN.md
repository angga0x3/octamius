# Design direction

This file is the source of identity for the Lintas interface. It is direction, not a
filter; the filter lives in the antislop rules.

## What this is

A dense desktop tool for people who already live in a terminal. It is not a landing
page, not a dashboard, and not a place where whitespace decorates. Every pixel earns
its space by making a host, a session or a file easier to find.

Dial: **ENERGY 1 / RHYTHM 2 / MOTION 1**.

- ENERGY 1: the interface does not announce itself. Content is the signal.
- RHYTHM 2: the sidebar, the tab strip and the terminal area have different densities,
  but the whole thing reads as one surface.
- MOTION 1: transitions exist only to preserve context (panel open, tab switch). No
  entrance animations, no parallax.

## Identity

"Lintas" means crossing. The one recurring gesture is a **waypoint tick**: a 2px
45-degree mark used in three places only: the active host in the sidebar, the active
tab, and section labels. It is the only decorative element in the app. Do not add a
second motif.

Not a grid, not a glow, not glass. Status is carried by color and a dot, never by
animation.

## Palette

Two neutrals plus one accent, and a status set that stays out of the accent's way.

| Token | Light | Dark | Use |
|---|---|---|---|
| `paper` | `#F6F5F2` | | app background, warm rather than clinical white |
| `panel` | `#FFFFFF` | `#1C2024` | elevated surfaces: terminal pane, dialogs |
| `ink` | `#14171A` | `#E6E8EA` | primary text |
| `muted` | `#5A626B` | `#9AA3AC` | secondary text, timestamps, sizes |
| `line` | `#DCDAD4` | `#2A3036` | 1px separators, the only border weight used |
| `accent` | `#E0A100` | `#E0A100` | fill only: active row, focus ring, primary button background |
| `accent-ink` | `#8A5A00` | `#E0A100` | accent as text or icon, links |
| `ok` | `#2E7D4F` | `#4FC27B` | connected |
| `warn` | `#8A5A00` | `#E0A100` | degraded, reconnecting |
| `bad` | `#B3261E` | `#F2837B` | failed, host key changed |

Measured contrast (WCAG 2.1, computed, not estimated):

| Pair | Ratio |
|---|---|
| ink on paper | 16.50 |
| muted on paper | 5.68 |
| accent-ink on paper | 5.44 |
| ink on accent fill | 7.94 |
| ink text on panel (light) | 16.50 |
| light text on graphite | 14.65 |
| muted on graphite | 7.03 |
| ok on paper | 4.63 |
| bad on paper | 6.00 |
| ok on graphite | 8.00 |
| bad on graphite | 7.12 |

Amber is a fill, never small text on light backgrounds: `#E0A100` on `paper` is 2.10
and fails AA. That is why `accent-ink` exists as a separate token.

## Typography

- UI: **IBM Plex Sans**. Reason: humanist letterforms stay legible at 12.5px in a
  dense list, and the family covers Latin Extended cleanly, which matters for server
  labels in mixed languages. Not Inter, because dense tool UIs already look like Inter
  and the difference in numerals is worth having.
- Terminal: **JetBrains Mono**. Reason: box drawing and Nerd Font patching are what
  people already install, and xterm needs a monospace with unambiguous `0O` and `1l`.

Scale: 12.5px UI, 13px terminal default, 11px for metadata. Two weights only: 400 and
600. No uppercase tracking labels anywhere.

## Layout metrics

| Thing | Value |
|---|---|
| Base grid | 4px |
| Row height (host list) | 32px |
| Control height | 28px |
| Radius: inputs, buttons, rows | 4px |
| Radius: floating panels | 8px |
| Border | 1px, `line` |
| Shadow | floating panels only (command palette, menus, dialogs) |

Radius is uniform on purpose: 4px reads as a tool, 8px reads as a consumer app, and
mixing them makes the chrome look accidental. Shadow marks elevation (a layer above the
document), never decoration.

## Rules that follow from the above

1. The terminal pane is the only area allowed to have no padding. Chrome hugs it.
2. Status uses a 6px dot plus text. Color alone never carries meaning.
3. Focus ring: 2px `accent` with 1px offset, visible on every interactive element,
   including rows, tabs and the terminal search field.
4. The command palette (Ctrl+K) is the only full-screen overlay. It gets a shadow
   because it covers content.
5. Empty states say what to do next in one sentence and offer the action inline. No
   illustration.
6. Both themes ship. The default follows the OS, and the toggle is real.