# ADR-0001: Tauri 2 with a raw binary IPC path for terminal data

Status: accepted
Date: 2026-11-28

## Context

The app is a terminal. Keyboard input goes to the backend and terminal output comes
back, continuously, and output bursts (a 50 MB `cat`) must not stall the UI. The shell
choice also decides installer size, cold start and the security model of the renderer.

Options considered:

| Option | Rejected because |
|---|---|
| Electron | 80 to 150 MB installer, its own Chromium, high idle RAM. Tabby already occupies that niche. |
| WinUI 3 / .NET | Windows only. Contradicts G-6 (cross-platform ready). |
| Tauri 1 | Older capability model, worse IPC for binary. |

Tauri 2 wins on size (uses the system WebView2), on a capability-based permission model,
and on letting all network and crypto work live in Rust.

## Decision

Use Tauri 2. Two consequences are part of the decision, not implementation details:

**1. Terminal data uses the raw IPC body, not JSON.** `Channel<Vec<u8>>` serialises as a
JSON array of numbers: a 50 MB read becomes a several hundred MB string, and the WebView
spends more time parsing than the terminal spends rendering. The contract is:

```rust
on_data: Channel<tauri::ipc::InvokeResponseBody>
// backend: on_data.send(InvokeResponseBody::Raw(chunk))
// frontend: term.write(new Uint8Array(buffer))
```

Input takes the same path in reverse: `invoke` with an `ArrayBuffer` body, decoded in
Rust as `InvokeBody::Raw`.

**2. Output is batched and flow controlled.** The backend accumulates output and flushes
on whichever comes first: 8 ms elapsed, or 16 KiB buffered. If the frontend has not
acknowledged the previous batch (one in-flight batch per session), the backend stops
reading from the SSH channel. Backpressure lives in the SSH engine, so a slow renderer
slows the TCP window instead of growing an unbounded queue.

## Consequences

- Every command must be declared in a capability file. Anything not listed is
  unreachable from the WebView, including shell execution.
- The `shell` plugin is disabled. Process spawning happens in Rust and is never reachable
  from JavaScript.
- CSP is strict: `script-src 'self'`, `object-src 'none'`, `base-uri 'none'`,
  `frame-ancestors 'none'`. `style-src 'unsafe-inline'` stays because xterm writes
  inline styles.
- Testing the IPC path needs a measurement, not an opinion. The M0 spike must record:
  keystroke round trip p99, dropped frames during a 50 MB read, and RSS after 20 tabs.
  If p99 latency overhead exceeds 5 ms over OpenSSH CLI, revisit the batching window.

## Open questions

- Does `InvokeResponseBody::Raw` keep zero copies through the WebView2 bridge on
  Windows, or does it base64 through the message channel? Measure in the spike.
- WebGL context limits change the renderer plan, see ADR-0004.