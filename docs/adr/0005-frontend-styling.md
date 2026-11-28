# ADR-0005: Styling with design tokens and hand-written CSS

Status: accepted
Date: 2026-11-29

## Context

The technical specification proposed Tailwind + Radix UI (shadcn/ui). The UI that actually
shipped from the owner's mockup is a dense, bespoke desktop chrome: a 232px sidebar of
20px rows, a route map drawn in SVG, an inspector with dotted leader lines, a tab strip
with custom overflow, and four separate surfaces that share geometry but not layout.

Tailwind would add a second, parallel vocabulary for spacing and colour on top of the
token layer in `DESIGN.md`, which is the thing that has to stay single-sourced. A class
list like `flex items-center gap-2 px-3 text-[12.5px]` also obscures intent in review of a
security-sensitive client, where the reviewer's attention belongs on IPC and secret
handling, not on decoding layout.

Radix was evaluated for the pieces that exist today: one modal, one command palette, one
segmented control. Hand-rolling them took roughly 120 lines including focus trapping and
Escape handling, and they are auditable in place. Radix becomes justified when a tree,
combobox or date picker appears, not before.

## Decision

1. **Tokens in CSS custom properties**, defined once in `apps/desktop/src/styles/tokens.css`.
   Every colour, radius, font and focus ring comes from there. `DESIGN.md` documents the
   palette with measured contrast.
2. **Hand-written CSS** in two files (`tokens.css` for primitives, `app.css` for shell and
   screens), with BEM-ish class names that match the domain vocabulary (`brow`, `rnode`,
   `stn`, `line-badge`).
3. **No remote assets.** Geist, Geist Mono and Instrument Serif are bundled as woff2 in
   `src/assets/fonts`; icons come from `@phosphor-icons/react`, which is tree-shaken at
   build time. The CSP has no remote origin in `default-src`, `script-src`, `font-src` or
   `img-src`, so a CDN cannot creep back in by accident.
4. **No `dangerouslySetInnerHTML`.** Not a lint rule yet, but a hard rule in
   `CONTRIBUTING.md`: when the terminal lands, output goes through `term.write(Uint8Array)`,
   never through React's HTML path.

## Consequences

- One source of truth for visual decisions. Changing the accent is one function call.
- Contributors need to read the CSS, which is a smaller surface than a utility DSL but not
  free. The class names are the component names, so the mapping is direct.
- We own accessibility for dialogs and the palette. The current implementations focus the
  first field, trap nothing (there is only one focusable layer), and close on Escape; when
  nested dialogs appear, this must be revisited and Radix reconsidered.
- Bundle: 357 KB JS (105 KB gzip) and 27 KB CSS (6 KB gzip) for the whole shell, fonts
  aside. Tailwind's reset plus utilities would not have been smaller.

## Revisit trigger

A second nested dialog, a virtualised list with keyboard navigation, or a form with more
than a dozen fields. At that point, adopt Radix primitives for focus management and keep
the token layer as is.