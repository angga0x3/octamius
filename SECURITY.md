# Security policy

## Reporting

Report vulnerabilities through GitHub Security Advisories on this repository, or by
email to the maintainer listed in `CODEOWNERS` once it exists. Do not open a public
issue.

Target: first response within 72 hours, a fix or mitigation plan within 14 days for
issues rated high or critical.

## Scope

In scope:

- The vault: KDF parameters, key wrapping, field sealing, recovery key handling.
- The store: schema constraints that prevent data leakage or corruption.
- The importers: parsers processing untrusted files.
- The IPC boundary once the desktop shell exists: command validation, capability scope.

Out of scope:

- Local malware running as the same Windows user. It can read process memory and the
  user's DPAPI secrets; the design minimises exposure but does not claim to defeat it.
- Physical access to an unlocked machine.
- Denial of service through a malicious SSH server (we will fix crashes, not slow servers).

## Design commitments

1. **Field-level AEAD with associated data.** Every sealed column is bound to
   `table:column:row_id`. Moving a ciphertext to another row or column fails
   authentication.
2. **Separate DEK and KEK.** Changing the master password re-wraps 32 bytes. It never
   re-encrypts user data, and it cannot be used to recover a forgotten password.
3. **A recovery key exists.** Shown once at setup. Losing both the password and the
   recovery key means the data is unrecoverable, by design.
4. **Windows Hello is a gate, not a key.** `UserConsentVerifier` proves a human is
   present; it does not bind the DEK to the biometric hardware. Binding requires a
   CNG key under the Passport KSP, which is tracked in `docs/adr/0003-vault-crypto.md`.
   Any UI text claiming more than "unlock convenience" is a bug.
5. **No telemetry.** Update checks send the app version and nothing else. Crash reporting
   is opt-in and self-hostable.
6. **Logs never contain secrets.** `SecretString` and `Zeroizing` types have no
   `Display`, and session logging is off by default.

## Cryptography

- Argon2id, m=64 MiB, t=3, p=4, 16-byte salt, 32-byte output. Stored per vault so the
  cost can be raised later on the next unlock.
- XChaCha20-Poly1305 with a 24-byte random nonce per seal.
- Randomness from the OS CSPRNG via `getrandom`.
- Known-answer tests for both primitives are checked against libargon2 and libsodium,
  two independent implementations. See `crates/lintas-vault/src/kdf.rs` and
  `crates/lintas-vault/src/secretbox.rs`.

Do not add a primitive that is not already in RustCrypto and audited. Do not implement
your own KDF, padding scheme or nonce strategy.