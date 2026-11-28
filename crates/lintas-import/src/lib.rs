//! Importers for everything a Windows SSH user already has.
//!
//! Parsers are pure: text in, structured data out, no filesystem access. The
//! caller decides what to read, which keeps path traversal and fuzzing surface
//! in one auditable place.

pub mod ppk;
pub mod ssh_config;

pub use ppk::{PpkError, PpkKey};
pub use ssh_config::{ResolvedHost, SshConfig, parse_ssh_config};
