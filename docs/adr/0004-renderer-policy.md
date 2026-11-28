# ADR-0004: Terminal renderer policy under a WebGL context cap

Status: accepted
Date: 2026-11-28

## Context

xterm.js with the WebGL addon is the fastest renderer, and Chromium (therefore WebView2)
limits the number of live WebGL contexts per renderer process to roughly 16. Past that,
the oldest context is lost and the terminal goes black until it is recreated.

The product target is 50 concurrent tabs. A naive "one WebGL instance per terminal" hits
the cap at one third of that, and a GPU process crash takes every context down at once.

## Decision

Renderer assignment is a managed pool, not a per-tab choice.

| State of a terminal | Renderer | Data handling |
|---|---|---|
| Visible, focused or in the active split | WebGL | written immediately |
| Visible but background split | WebGL if the pool has a free context | written immediately |
| Background tab, within the LRU window | none | bytes accumulate in a ring buffer, capped at 256 KiB |
| Background tab, outside the LRU window | none | bytes are dropped after updating the emulator state |

On tab activation, a terminal requests a context from the pool; the least recently used
visible terminal releases its WebGL addon and falls back to the DOM renderer. Terminals
never hold a context while hidden for more than the pool's capacity.

Context loss (`webglcontextlost`) is treated as a normal event: dispose the addon, fall
back to DOM, re-request a context after 250 ms. Scrollback survives because it lives in
the emulator, not the renderer.

The 256 KiB ring cap is deliberate: it is enough for a shell prompt and a build log tail,
and it keeps 50 background tabs under a predictable memory budget. Dropping bytes beyond
it is a documented behaviour, not a leak.

## Consequences

- Switching to a background tab can lose the oldest scrollback of output produced while
  hidden. The alternative, unbounded buffering, costs 50 times more memory for content
  nobody looked at.
- The pool size needs measurement on target hardware, starting at 8.
- Throughput benchmarks must run with the pool saturated, not with a single tab, or they
  will report numbers the real app cannot reach.

## Open questions

- Does WebView2 on Windows 10 (as opposed to 11) behave differently on context loss when
  hardware acceleration is unavailable? The spike records the context ceiling on both.
## Implementation status

The pool exists at capacity one: only the active terminal holds a WebGL addon, and it is
disposed when the tab loses focus, so hidden tabs fall back to the DOM renderer. That is
enough for the current single-pane tabs and it is the part that matters for the context
ceiling. The LRU ring buffer for hidden output is not implemented yet: hidden terminals
still receive every byte and xterm keeps its own scrollback, so memory grows with output
volume until the tab is closed. Widening the pool is deferred until splits land, and the
ring buffer is tracked with them.
