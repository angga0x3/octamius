# ADR-0002: russh as the SSH engine, with four known gaps

Status: accepted, with a measurement gate
Date: 2026-11-28

## Context

`russh` is the only maintained pure-Rust async SSH implementation with no OpenSSL
dependency. `ssh2` binds libssh2, is blocking, and drags in C. Vendoring OpenSSH is a
licensing and maintenance problem.

What `russh` does provide: transport, KEX, host key algorithms including the `rsa-sha2-*`
family, password, public key and keyboard-interactive auth, session channels with PTY and
resize, and `direct-tcpip` channel opening.

What it does not provide, and which this project must therefore write:

| Gap | Plan | Milestone |
|---|---|---|
| `known_hosts` storage and verification | Own implementation on top of `lintas-store`, comparing SHA256 fingerprints per host+port+key type | M1 |
| ProxyJump / multi-hop | Chain `direct-tcpip` channels and feed the stream into `client::connect_stream`. Nested connections are serialised, not parallel. | M1 |
| Agent forwarding (`auth-agent-req@openssh.com`) | Requires a channel-open handler that proxies to the local agent. Non-trivial. | M2, not M1 |
| X11 forwarding | Not implemented upstream. Treat as research, not a feature. | not planned for v1 |

Agent *client* support (using Windows OpenSSH agent or Pageant) is separate from agent
forwarding and is available.

## Decision

Adopt `russh` and treat the four gaps as first-class work with their own tests, not as
"we will figure it out". Keep the engine behind the traits in `crates/lintas-ssh` so a
replacement engine is a new module, not a rewrite of the session manager.

## Measurement gate

The engine choice is provisional until the spike produces numbers. The revision trigger
is a server compatibility matrix failure that cannot be worked around with a legacy
algorithm toggle, or throughput below 80% of `scp` on a 1 Gbps link with AES-GCM
hardware acceleration available.

Characterise against: OpenSSH 7.4, 8.9, 9.6, 10.x, Dropbear, and one network appliance
image (Cisco IOS or MikroTik RouterOS, whichever is available).

## Consequences

- No OpenSSL anywhere. `cargo-deny` bans `openssl-sys` so the promise cannot silently
  break.
- Prefer `aes256-gcm@openssh.com` when the CPU has AES-NI; it beats pure-Rust
  ChaCha20-Poly1305 on every x64 machine tested so far. Default stays modern-only, with
  legacy algorithms opt-in per host.
- `russh-sftp` is assessed in M3. If it lags on pipelining, implement SFTP v3 framing
  directly on the channel: the protocol is small and the server caps concurrent
  requests, so a naive parallel-transfer design fails regardless of library.
## Measurements so far

Taken with `cargo test --release -p lintas-ssh --test loopback` against OpenSSH 9.6 on
loopback, 2026-11-28.

| What | Result | Reading |
|---|---|---|
| PTY output throughput | 5.5 MB/s, 60 chunks for 1 MB, largest chunk 23.9 KB | Batching works: ~17 KB per IPC message instead of one per packet. The figure is pty and `seq` limited, not the engine ceiling, so it does not yet answer the 1 Gbps question. |
| Jump chain | 2 hops connect and run a shell | `direct-tcpip` chaining is correct against real sshd. |
| Host key policy | unknown refused with fingerprint, TOFU records, changed key refused | The dialog flow the UI needs is available as typed errors. |

Still unmeasured: Tauri IPC round trip, AES-GCM versus ChaCha20 throughput on target
hardware, and behaviour against a 1 Gbps link. Those need the desktop shell.
