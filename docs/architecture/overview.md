# Architecture overview

```
+--------------------------------------------------------------+
|  apps/desktop (React + xterm.js)                             |
|  features: hosts, terminal, sftp, tunnels, keychain, snippets|
+---------------------------|----------------------------------+
                            | Tauri IPC
                            | commands: JSON (small, typed)
                            | terminal data: raw bytes, batched
+---------------------------v----------------------------------+
|  apps/desktop/src-tauri  (thin: validation, state, wiring)    |
+---------------------------|----------------------------------+
                            |
    +-----------------------+------------------------+
    |            lintas-core (domain types)          |
    +-----------------------+------------------------+
             |                    |                 |
   +---------v------+   +---------v------+  +-------v--------+
   | lintas-ssh     |   | lintas-vault   |  | lintas-import  |
   | (russh, M1)    |   | Argon2id, AEAD |  | ssh_config,PPK |
   +---------+------+   +---------+------+  +-------+--------+
             |                    |                 |
   +---------v------+   +---------v------+  +-------v--------+
   | lintas-pty     |   | lintas-store   |  | lintas-sftp    |
   | ConPTY (M2)    |   | SQLite, repos  |  | (M3)           |
   +---------+------+   +----------------+  +----------------+
             |
   +---------v------------------------------------------+
   | lintas-platform: SecretStore, BiometricAuth, paths |
   +----------------------------------------------------+
```

## Layering rules

1. `lintas-core` has no I/O. If it needs a file or a socket, the type belongs elsewhere.
2. `lintas-store` never decrypts. It stores and returns opaque `BLOB`s. Anything that
   needs plaintext receives a `&Vault`.
3. `lintas-ssh`, `lintas-sftp` and `lintas-pty` expose traits only. Implementations are
   modules inside them or in `lintas-platform`, never in the Tauri crate.
4. `src-tauri` contains no business logic. It validates input, calls a service, maps
   errors for the frontend.

## Credential resolution

First hit wins, and nothing is copied between layers:

```
host.password_enc  ->  identity.password_enc  ->  nearest group default  ->  prompt
host.key_id        ->  identity.key_id        ->  group default
```

A resolved credential exists as `Credentials` for the duration of one connection attempt
and is dropped afterwards. The vault is not consulted again unless the connection is
re-established.

## Session data flow

```
keystroke -> xterm onData -> invoke(raw) -> SessionManager -> russh channel
server    -> russh -> 8 ms / 16 KiB batch -> Channel<Raw> -> term.write
                        |
                        +-- one in-flight batch per session; a missed ack stops reads
```

## Failure boundaries

| Failure | Behaviour |
|---|---|
| SSH drops | Tab shows a reconnect banner. Auto-reconnect is opt-in. |
| Host key changed | Connection blocked, fingerprint diff shown, no override without an explicit "replace key" action. |
| Vault locked mid-session | Existing sessions continue: their credentials are already in memory. New connections prompt. |
| Database write fails | The operation returns an error; no partial multi-table write survives, every multi-table path uses a transaction. |
| WebGL context lost | Fall back to DOM renderer, recreate the context asynchronously (ADR-0004). |