# ADR-0003: Vault key hierarchy

Status: accepted
Date: 2026-11-28

## Context

The vault holds passwords, private keys and snippets. It must survive a stolen
`lintas.db`, a forgotten master password (with a documented escape hatch), and a future
password change without re-encrypting everything.

## Decision

```
master password
   |  Argon2id, m=64 MiB, t=3, p=4, salt 16B, out 32B
   v
  KEK ---XChaCha20-Poly1305(wrap)---> wrapped DEK (72 bytes)  [vault_keys]
                                        |
                                       DEK (32B, random, per vault, versioned)
                                        |
                     XChaCha20-Poly1305(seal) with AAD per cell
                                        v
                        hosts.password_enc, ssh_keys.private_key_enc, ...
```

### Details that are decisions, not details

**The DEK is separate from the KEK.** A password change re-wraps 72 bytes. It does not
touch user data, and it is atomic.

**The DEK is versioned.** `vault_keys.key_version` increments on rotation. Rotation
generates a new DEK, re-seals every sealed column inside one transaction, then flips the
active row. A partial rotation is impossible because the transaction either commits the
new version or leaves the old one active.

**Associated data binds a ciphertext to a cell.** AAD is
`"lintas.aad.v1" \0 table \0 column \0 row_id`. Copying a password blob from one host to
another, or from `hosts` into `identities`, fails authentication. This is cheap and kills
a whole class of confused-deputy bugs.

**There is no separate verifier field.** The spec called for one, but AEAD already
authenticates the unwrap: a wrong password and a corrupted wrap are the same failure.
Adding a verifier would only create a cheaper oracle.

**A recovery key exists.** 32 random bytes, Crockford base32 with a two-byte SHA-256
checksum, shown once at setup. It wraps the DEK with an HKDF-derived KEK. Without this,
a forgotten password destroys the vault and every support request becomes "your data is
gone". The checksum is there because people transcribe this by hand, and a single
mistyped character should say "invalid" instead of "wrong key".

**Windows Hello is a gate, and the UI must say so.** `UserConsentVerifier` proves a human
is present. It does not tie the DEK to the biometric hardware. Real binding needs a CNG
key under the Passport key storage provider with an `NCRYPT_UI_POLICY` requiring Hello,
so that the OS will not release the key without a biometric check. That work is M4 and
until it lands, the feature is labelled "unlock convenience" in the UI. Also note that
`UserConsentVerifier` cannot be called from a plain Win32 app: it needs
`IUserConsentVerifierInterop::RequestVerificationForWindowAsync` with the window handle.

**Rollback is detected, not prevented.** Replacing `lintas.db` with an older copy would
restore revoked credentials. A monotonic counter stored in the OS secret store, compared
at unlock, turns that into a warning. It cannot stop an attacker who also rolls back the
secret store, and the docs say so.

## Rejected alternatives

| Alternative | Reason |
|---|---|
| SQLCipher (whole-file encryption) | Metadata becomes unqueryable and unindexable; host search needs plaintext labels. |
| Single key from the password, no DEK | Password change re-encrypts everything and cannot be interrupted safely. |
| DPAPI-only mode as the default | Same-user malware decrypts silently, and it makes "your vault is encrypted" misleading. Kept as an explicit opt-in with a warning. |
| Storing the DEK in Credential Manager as the primary path | Credential Manager blobs cap at 2560 bytes and are readable by anything running as the user. Fine for the Hello-gate blob, not for the primary key. |

## Test obligations

- KAT for Argon2id against libargon2, and for XChaCha20-Poly1305 against libsodium.
- AAD confusion must fail (covered).
- Wrong password must return the same error as a corrupted wrap (covered).
- Rotation must leave old ciphertexts unreadable and new ones readable (covered).
- Recovery key must restore access to data sealed before the password was lost (covered).