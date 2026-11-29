# Lintas

An SSH client and terminal manager for Windows. Open source, local first, no account
required, no telemetry.

Status: **M3, SFTP and tunnels**. The vault, the SQLite schema, the importers, the SSH
engine, the terminal, the keychain, jump chains, SFTP, local and SOCKS5 forwarding and SSH
agent authentication are implemented and tested against a real OpenSSH server. Remote forwarding is still a contract.
A Windows installer is built by CI on every push to `main`.

## Why this exists

Termius classifies vaults, SFTP and sync as paid features. Those are the parts that
matter, and none of them need a server to work. Lintas keeps them local, encrypts the
vault with a key derived from a master password, and will offer a self-hosted sync
server in phase 2 instead of a subscription.

## What works today

| Area | State |
|---|---|
| `lintas-vault` (Argon2id, XChaCha20-Poly1305, DEK, recovery key) | Implemented, KAT-verified against libargon2 and libsodium |
| `lintas-store` (SQLite schema, migrations, host/group/known-host/key repositories) | Implemented, 26 tests |
| `lintas-import` (`~/.ssh/config`, PuTTY `.ppk` parse) | Implemented, 24 tests |
| `lintas-core` (domain types, secret wrapper) | Implemented |
| `lintas-ssh` (russh engine, host key policy, jump chains, batching) | Implemented, 6 tests against a real sshd |
| `apps/desktop` (React + Tauri shell, lock, host board, route map, palette) | Implemented for host management |
| SSH and local terminal in the UI (xterm.js, raw IPC channel, ack backpressure) | Implemented; password and key auth |
| Keychain (Ed25519 generation, OpenSSH/PEM/PPK import, sealed at rest) | Implemented, 7 unit tests plus key auth against a real sshd; PPK and passphrase keys are converted at import |
| `lintas-platform` | Contracts only |
| `lintas-sftp` (list, stat, mkdir, rename, remove, streaming upload and download, cached client) | Implemented, 4 tests plus a round trip against a real sshd |
| `lintas-pty` | Implemented, shell detection and ConPTY on Windows |
| Jump chains (every hop authenticated, per-hop host keys, password prompt per hop) | Implemented, 2 tests against two chained sshd instances |
| Local port forwarding (loopback only, tied to the session, per-connection failure isolated) | Implemented, traffic round trip through a real sshd |
| SOCKS5 dynamic forwarding (CONNECT, IPv4/IPv6/domain, remote DNS) | Implemented, 7 protocol tests plus a handshake against a real sshd |
| Desktop UI (lock, hosts, keychain, tunnels, plan, settings, SFTP panel) | Implemented, 41 browser checks and 15 component tests |
| Agent auth (Unix `SSH_AUTH_SOCK`, Windows OpenSSH pipe, identity walk) | Implemented, 2 tests against a real ssh-agent |
| Remote forwarding | Not wired; contract and engine only |

Test suite: 106 unit tests (`cargo test --workspace`) plus 6 integration tests against a
real OpenSSH server:

```sh
sudo tests/fixtures/local-sshd.sh start
eval "$(sudo tests/fixtures/local-sshd.sh env)"
cargo test -p lintas-ssh --release --test loopback -- --nocapture
```

## Build

Requires Rust 1.88 or newer for the core crates and 1.90 for the desktop shell (Tauri 2.12), Node 22 and pnpm 11 for the UI.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Frontend:

```sh
pnpm install
pnpm typecheck
pnpm test
pnpm dev          # http://localhost:5173, runs against an in-memory demo bridge
pnpm tauri dev    # the real shell; needs the Tauri prerequisites for your OS
```

Outside the Tauri shell the UI talks to a demo bridge in memory and says so in the status
bar. Inside the shell the same calls hit the SQLite vault through the Tauri commands in
`apps/desktop/src-tauri/src/commands.rs`.

The Windows desktop app lives in `apps/desktop` and is excluded from the workspace so
the core crates stay buildable on any host. It needs the Tauri prerequisites for
Windows and is built in CI.

## Layout

```
crates/lintas-core      domain types, no I/O
crates/lintas-vault     Argon2id KDF, XChaCha20-Poly1305 field sealing, DEK rotation
crates/lintas-store     SQLite, migrations, repositories
crates/lintas-import    ssh_config and PPK parsers
crates/lintas-ssh       russh engine: host keys, batching, sessions, local forwards
crates/lintas-sftp      SFTP client, streaming transfers, path normalisation
crates/lintas-pty       shell detection and PTY sessions (ConPTY on Windows)
crates/lintas-platform  OS traits: PTY backend, secret store, biometric gate
docs/adr                architecture decisions
docs/architecture       how the pieces fit
```

## Security

Read [SECURITY.md](SECURITY.md) before reporting a vulnerability. Two properties are
non-negotiable and are enforced in code, not by convention:

1. Secrets are `Zeroize` types with no `Display` impl, so `format!` on one does not compile.
2. Sealed columns carry associated data binding them to `table:column:row_id`, so a
   ciphertext copied to another row fails to decrypt.

## License

GPL-3.0-or-later for the client. Library crates may be relicensed to MIT OR Apache-2.0
if a reusable component is extracted, see `docs/adr/0005-licensing.md` once that exists.

The name "Lintas" is a working codename. A trademark check is pending before the first
public release, see `docs/adr/0006-naming.md`.