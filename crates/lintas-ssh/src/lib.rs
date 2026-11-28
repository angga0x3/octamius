//! SSH engine contract.
//!
//! M0 ships the interfaces, not the transport. The `russh` implementation lands
//! in M1 behind these types so the session manager, the IPC layer and the tests
//! can be written without waiting for the engine.
//!
//! Known gaps in `russh` that this layer has to fill itself, tracked in
//! `docs/adr/0002-ssh-engine-russh.md`:
//!   * known_hosts storage and verification (none upstream)
//!   * ProxyJump chaining via `direct-tcpip` + `connect_stream`
//!   * agent forwarding (`auth-agent-req@openssh.com`)
//!   * X11 forwarding (not planned for v1)

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyFingerprint {
    pub key_type: String,
    /// `SHA256:base64` without padding, the format OpenSSH prints.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnownHostVerdict {
    Match,
    Unknown {
        presented: HostKeyFingerprint,
    },
    /// The server offered a different key than the one on file. Never
    /// auto-accept: this is the exact shape of an interception.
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

/// Credentials resolved from the vault, valid for one connection attempt.
///
/// `Zeroizing` because the whole point is to hand this across crate boundaries
/// as briefly as possible.
pub enum Credentials {
    Password(Zeroizing<String>),
    Key {
        private_key: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
    Agent,
    KeyboardInteractive,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password(_) => f.write_str("Credentials::Password(<redacted>)"),
            Self::Key { .. } => f.write_str("Credentials::Key(<redacted>)"),
            Self::Agent => f.write_str("Credentials::Agent"),
            Self::KeyboardInteractive => f.write_str("Credentials::KeyboardInteractive"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectTarget {
    pub hostname: String,
    pub port: u16,
    pub username: String,
    /// Ordered ProxyJump chain, first hop first.
    pub jump_chain: Vec<ConnectTarget>,
}

#[derive(Debug, Error)]
pub enum SshError {
    #[error("host key verification failed")]
    HostKeyRejected,
    #[error("authentication failed")]
    AuthFailed,
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("channel closed")]
    ChannelClosed,
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
}

#[async_trait]
pub trait SshEngine: Send + Sync {
    async fn connect(
        &self,
        target: &ConnectTarget,
        credentials: Credentials,
    ) -> Result<Box<dyn SshSession>, SshError>;
}

#[async_trait]
pub trait SshSession: Send {
    async fn write(&mut self, data: &[u8]) -> Result<(), SshError>;
    async fn resize(&mut self, cols: u16, rows: u16) -> Result<(), SshError>;
    async fn take_output(&mut self) -> Result<tokio::sync::mpsc::Receiver<Vec<u8>>, SshError>;
    /// Opens a `direct-tcpip` channel, used by both port forwarding and the
    /// next hop of a jump chain.
    async fn open_direct_tcpip(
        &mut self,
        target: &str,
        port: u16,
    ) -> Result<Box<dyn TunnelStream>, SshError>;
    async fn close(&mut self) -> Result<(), SshError>;
}

#[async_trait]
pub trait TunnelStream: Send {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, SshError>;
    async fn write(&mut self, data: &[u8]) -> Result<(), SshError>;
    async fn shutdown(&mut self) -> Result<(), SshError>;
}

/// Detects the classic "the connection dropped" states so the UI can offer
/// reconnect instead of a frozen tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Authenticating,
    Ready,
    /// Keepalive missed; the session may still recover within the grace window.
    Degraded,
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_never_debug_as_plaintext() {
        let credentials = Credentials::Key {
            private_key: Zeroizing::new("-----BEGIN OPENSSH PRIVATE KEY-----".to_string()),
            passphrase: Some(Zeroizing::new("hunter2".to_string())),
        };
        let rendered = format!("{credentials:?}");
        assert!(rendered.contains("redacted"));
        assert!(!rendered.contains("hunter2"));
    }
}
