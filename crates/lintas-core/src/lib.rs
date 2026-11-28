//! Domain types shared by every Lintas crate.
//!
//! This crate holds no I/O and no platform code. Anything that needs to cross
//! the IPC boundary or be persisted lives here so the SSH engine, the store and
//! the Tauri shell all speak the same vocabulary.

pub mod error;
pub mod forward;
pub mod host;
pub mod id;
pub mod secret;

pub use error::{CoreError, Result};
pub use forward::{ForwardKind, PortForward};
pub use host::{AuthMethod, Host, HostOptions, now_millis};
pub use id::{GroupId, HostId, IdentityId, KeyId, SessionId, SnippetId};
pub use secret::SecretString;
