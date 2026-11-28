//! Vault cryptography.
//!
//! Three layers, deliberately separate:
//!
//! 1. [`KdfParams`] + [`derive_kek`]: master password to key encryption key.
//! 2. [`WrappedDek`]: the data encryption key, sealed under the KEK. Changing
//!    the master password re-wraps 72 bytes, it never touches user data.
//! 3. [`seal`] / [`open`]: per-field encryption with associated data that binds
//!    a ciphertext to one cell. Moving a password blob to another row fails to
//!    decrypt instead of silently succeeding.
//!
//! This crate does no I/O, never logs, and never formats a secret.

mod aad;
mod error;
mod kdf;
mod key;
mod recovery;
mod secretbox;
mod vault;

pub use aad::FieldAad;
pub use error::VaultError;
pub use kdf::{KdfParams, SALT_LEN, derive_kek};
pub use key::{Dek, WrappedDek};
pub use recovery::{RECOVERY_PHRASE_LEN, RecoveryKey};
pub use secretbox::{NONCE_LEN, SEAL_VERSION, open, reseal, seal};
pub use vault::{Vault, VaultKeyMaterial};

pub type Result<T> = std::result::Result<T, VaultError>;
