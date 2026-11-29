# ADR-0006: Key material is normalised at import, sealed at rest

Status: accepted
Date: 2026-11-29

## Context

SSH keys arrive in four shapes that every tool has to handle: OpenSSH private keys with and
without a passphrase, PEM (PKCS#1/PKCS#8) keys from older tooling, and PuTTY PPK files
(v1/v2/v3) that Windows users have on disk because PuTTY was the default client for a
decade. The obvious design spreads that variety across the whole application: the connect
path asks "which format is this?", the connect dialog branches on it, and the error a user
sees when a key is wrong depends on where the failure happened.

The alternative is to convert everything once, at the edge, and keep one internal form.

The vault already seals individual fields with authenticated encryption bound to
`table:column:row_id` (ADR-0003). A key body is just another field.

## Decision

1. **One internal form.** `apps/desktop/src-tauri/src/keychain.rs` converts every accepted
   input to an unencrypted OpenSSH private key with its comment stripped, plus its public
   half and its SHA-256 fingerprint. The `ssh-engine` only ever sees that form.
2. **Decryption happens at import, not at connect.** A passphrase-protected key is
   decrypted once with the passphrase the user supplies. The passphrase is sealed
   separately in `ssh_keys.passphrase_enc`, which exists for a future export as the
   original protected file, not for the connect path. The stored body never carries a
   cipher, so the vault is the only lock. A second lock the application would have to
   unlock anyway is a lock the application holds the key to.
3. **Generation is Ed25519 only.** Ed25519 is what OpenSSH recommends, what every server
   on Windows 10 1809+ accepts, and it needs no RNG plumbing beyond 32 random bytes.
   ECDSA and RSA remain import-only; offering to generate a 4096-bit RSA key in a client
   whose installer budget is 20 MB would also mean shipping a slower big-integer path for
   no benefit over Ed25519.
4. **The list is metadata.** `KeyRepo::list` returns label, algorithm, public key,
   fingerprint and whether a passphrase arrived with it. Reaching the private half requires
   `KeyRepo::private_key_enc`, and that returns sealed bytes. `lintas-store` still never
   decrypts.
5. **Deleting a key that a live host points at is refused**, with the host count in the
   error. A tombstoned key behind a live host would turn into an `auth_failed` at connect
   time, which is the worst place to discover a bookkeeping problem.
6. **Hosts keep their key when auth method changes.** An omitted `keyId` on update means
   "leave it", not "clear it": toggling to password and back must not lose the selection.

## Consequences

- The engine stays format-agnostic, and a bad key fails in the import dialog with a
  message the user can act on (`passphrase_required`, `bad_passphrase`, `bad_key`).
- The stored private key is protected only by the vault DEK. That is the same guarantee as
  passwords in the same database, and it is why locking the vault removes the key from
  memory rather than re-prompting per connection.
- Converting a PPK or an encrypted key is irreversible inside the app: the app cannot
  re-derive the original file without the sealed passphrase. Export is a later feature and
  must use `passphrase_enc` to re-encrypt, not just dump the body.
- The fingerprint is computed from the normalised key, so it matches `ssh-keygen -lf` on the
  public half. The app has no second fingerprint convention.
- Windows Hello stays an unlock gate (ADR-0003); it is not bound to individual keys.