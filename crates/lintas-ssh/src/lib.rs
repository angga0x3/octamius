//! SSH engine on top of `russh`.
//!
//! The engine owns four things `russh` leaves to the application:
//!
//! 1. **Host key policy.** The verification callback is async, so it can consult
//!    the known hosts store directly. An unknown or changed key aborts the
//!    connection with a typed error carrying the fingerprint, which is what the
//!    UI needs to show a dialog and then reconnect after the user decides.
//! 2. **Jump chains.** Each hop is a real SSH connection; the next hop rides a
//!    `direct-tcpip` channel through it. Earlier handles are kept alive because
//!    dropping one tears down the transport underneath.
//! 3. **Output batching.** Terminal data is coalesced to 8 ms or 16 KiB before
//!    it crosses the IPC boundary, and the send is awaited, so a slow consumer
//!    stops the read loop and the SSH window closes instead of memory growing.
//! 4. **Credential lifetime.** `AuthMaterial` is consumed by one connection
//!    attempt and dropped afterwards.

pub mod batch;
mod engine;
pub mod forward;
pub mod socks;

pub use batch::{BatchPolicy, Batcher};
pub use engine::{
    BoxedStream, ByteStream, Connection, Engine, EngineConfig, Opener, Session, SessionWriter,
    TerminalSize, UnknownHostPolicy, split_connection,
};
pub use forward::{LocalForward, start_local_forward};
pub use socks::{SocksForward, start_socks_forward};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

/// What the server presented, in the shape OpenSSH prints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyFingerprint {
    pub key_type: String,
    /// `SHA256:base64` without padding.
    pub sha256: String,
    /// The OpenSSH one-line form (`ssh-ed25519 AAAA... `) with no comment, so it
    /// can be written into known_hosts and compared with what `ssh-keygen -lf`
    /// prints on the server.
    pub public_key: String,
}

/// The address a key was presented from, so a hop can be named in a dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAddress {
    pub hostname: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnownHostVerdict {
    Match,
    Unknown {
        presented: HostKeyFingerprint,
    },
    /// The server offered a different key than the one on file.
    Changed {
        presented: HostKeyFingerprint,
        stored: HostKeyFingerprint,
    },
}

#[async_trait]
pub trait KnownHostVerifier: Send + Sync {
    async fn check(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<KnownHostVerdict, SshError>;

    async fn accept(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<(), SshError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub hostname: String,
    pub port: u16,
    pub username: String,
}

/// Authentication material for one hop. Consumed, not cloned.
pub enum AuthMaterial {
    Password(Zeroizing<String>),
    /// OpenSSH format, unencrypted. The keychain normalises passphrase-protected
    /// OpenSSH keys and PuTTY PPK files to this one form at import time.
    Key {
        private_key: Zeroizing<String>,
    },
    Agent,
    KeyboardInteractive,
}

impl std::fmt::Debug for AuthMaterial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password(_) => f.write_str("AuthMaterial::Password(<redacted>)"),
            Self::Key { .. } => f.write_str("AuthMaterial::Key(<redacted>)"),
            Self::Agent => f.write_str("AuthMaterial::Agent"),
            Self::KeyboardInteractive => f.write_str("AuthMaterial::KeyboardInteractive"),
        }
    }
}

pub struct Hop {
    pub endpoint: Endpoint,
    pub auth: AuthMaterial,
}

/// A chain of hops, destination last. A single host is a chain of one.
pub struct ConnectRequest {
    pub hops: Vec<Hop>,
    pub terminal: TerminalSize,
}

impl std::fmt::Debug for ConnectRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectRequest")
            .field(
                "hops",
                &self.hops.iter().map(|h| &h.endpoint).collect::<Vec<_>>(),
            )
            .field("terminal", &self.terminal)
            .finish()
    }
}

impl ConnectRequest {
    pub fn validate(&self) -> Result<(), SshError> {
        if self.hops.is_empty() {
            return Err(SshError::Invalid("connection needs at least one hop"));
        }
        if self.hops.len() > 8 {
            return Err(SshError::Invalid("jump chains are capped at 8 hops"));
        }
        for hop in &self.hops {
            if hop.endpoint.hostname.trim().is_empty() {
                return Err(SshError::Invalid("hop hostname is empty"));
            }
            if hop.endpoint.username.trim().is_empty() {
                return Err(SshError::Invalid("hop username is empty"));
            }
            if hop.endpoint.port == 0 {
                return Err(SshError::Invalid("hop port must not be zero"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Error)]
pub enum SshError {
    // Boxed because SshError is returned on the hot path (every write can fail)
    // and two inline fingerprints make it 144 bytes.
    #[error("host key is not known")]
    HostKeyUnknown {
        presented: Box<HostKeyFingerprint>,
        /// Which server in the chain presented it. Without this the UI can only
        /// trust the target's row, which is the wrong row behind a jump host.
        address: Box<HostAddress>,
    },
    #[error("host key changed")]
    HostKeyChanged {
        presented: Box<HostKeyFingerprint>,
        stored: Box<HostKeyFingerprint>,
        address: Box<HostAddress>,
    },
    #[error("authentication failed")]
    AuthFailed,
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("channel closed")]
    ChannelClosed,
    #[error("invalid input: {0}")]
    Invalid(&'static str),
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
}

impl From<russh::Error> for SshError {
    fn from(error: russh::Error) -> Self {
        SshError::Connect(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hop(host: &str) -> Hop {
        Hop {
            endpoint: Endpoint {
                hostname: host.into(),
                port: 22,
                username: "ops".into(),
            },
            auth: AuthMaterial::Agent,
        }
    }

    #[test]
    fn auth_material_never_prints_secrets() {
        let password = AuthMaterial::Password(Zeroizing::new("hunter2".to_string()));
        let key = AuthMaterial::Key {
            private_key: Zeroizing::new("-----BEGIN OPENSSH PRIVATE KEY-----".to_string()),
        };
        assert!(!format!("{password:?}").contains("hunter2"));
        assert!(!format!("{key:?}").contains("BEGIN OPENSSH"));
    }

    #[test]
    fn request_validation_rejects_empty_chains() {
        let request = ConnectRequest {
            hops: Vec::new(),
            terminal: TerminalSize::default(),
        };
        assert!(request.validate().is_err());
    }

    #[test]
    fn request_validation_rejects_empty_usernames() {
        let mut h = hop("db.internal");
        h.endpoint.username = "  ".into();
        let request = ConnectRequest {
            hops: vec![h],
            terminal: TerminalSize::default(),
        };
        assert!(request.validate().is_err());
    }
}
