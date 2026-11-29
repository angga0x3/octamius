//! SQLite persistence.
//!
//! Two rules hold across every repository:
//!
//! 1. Sealed columns are opaque. Repositories move bytes, they never decrypt.
//!    Decryption needs an unlocked vault, which lives above this crate.
//! 2. Anything the database can enforce (foreign keys, checks, unique partial
//!    indexes) is enforced there, not re-implemented in Rust.

pub mod db;
pub mod error;
pub mod repo;

pub use db::Database;
pub use error::{Result, StoreError};
pub use repo::hosts::{HostFilter, HostRepo};
pub use repo::keys::{KeyRepo, NewKey, StoredKey};
pub use repo::known_hosts::KnownHostRepo;
pub use repo::vault_keys::{StoredVaultKey, VaultKeyRepo};
/// Re-exported so downstream crates do not need to depend on sqlx directly and
/// cannot end up on a different version of it.
pub use sqlx::SqlitePool;
