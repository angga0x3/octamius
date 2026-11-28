//! Porting surface.
//!
//! Every OS-specific capability is a trait here, so moving to macOS or Linux
//! means adding an implementation, not editing call sites. Nothing in this
//! crate is allowed to leak a Windows handle into the domain layer.

use std::path::Path;

use async_trait::async_trait;
use lintas_pty::{PtyError, PtySession, PtySize, ShellProfile};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
#[error("platform capability unavailable: {0}")]
pub enum PlatformError {
    #[error("platform capability unavailable: {0}")]
    Unsupported(&'static str),
    #[error("secret store rejected the operation")]
    StoreFailed,
    #[error("secret not found")]
    NotFound,
}

#[async_trait]
pub trait PtyBackend: Send + Sync {
    async fn spawn(
        &self,
        profile: &ShellProfile,
        size: PtySize,
    ) -> Result<Box<dyn PtySession>, PtyError>;

    /// Shells available on this machine, discovered at runtime (WSL distros,
    /// PowerShell 7, Git Bash). An empty list is a valid answer.
    async fn detect_shells(&self) -> Result<Vec<ShellProfile>, PtyError>;
}

/// Stores opaque blobs in the OS secret store.
///
/// Callers only ever pass already-sealed material: a wrapped DEK, a recovery
/// blob. This trait must never receive a plaintext password or private key, so
/// that a compromised platform backend cannot read user credentials.
pub trait SecretStore: Send + Sync {
    fn store(&self, key: &str, secret: &[u8]) -> Result<(), PlatformError>;
    fn load(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError>;
    fn delete(&self, key: &str) -> Result<(), PlatformError>;
}

/// A user-presence check (Windows Hello, Touch ID, polkit).
///
/// This is a *gate*, not key material. Binding the DEK to the biometric
/// hardware is a separate job done with a platform key provider; see ADR-0003.
#[async_trait]
pub trait BiometricAuth: Send + Sync {
    async fn is_available(&self) -> bool;
    async fn verify(&self, reason: &str) -> Result<bool, PlatformError>;
}

/// Filesystem locations that differ per OS and per install mode.
#[derive(Clone, Debug)]
pub struct DataPaths {
    pub data_dir: std::path::PathBuf,
    pub log_dir: std::path::PathBuf,
    pub session_log_dir: std::path::PathBuf,
    pub portable: bool,
}

impl DataPaths {
    /// Portable mode keeps everything next to the executable, which is what
    /// people copying the app onto a USB stick expect.
    pub fn resolve(executable_dir: &Path, app_data_dir: &Path) -> Self {
        let portable = executable_dir.join("portable.flag").exists();
        let data_dir = if portable {
            executable_dir.join("data")
        } else {
            app_data_dir.to_path_buf()
        };
        Self {
            log_dir: data_dir.join("logs"),
            session_log_dir: data_dir.join("session-logs"),
            data_dir,
            portable,
        }
    }

    pub fn database_file(&self) -> std::path::PathBuf {
        self.data_dir.join("lintas.db")
    }
}

/// Nothing in the domain layer should be able to construct a "no-op" platform
/// backend by accident, so there is no `Default` implementation anywhere.
pub struct Unsupported;

#[async_trait]
impl PtyBackend for Unsupported {
    async fn spawn(
        &self,
        _profile: &ShellProfile,
        _size: PtySize,
    ) -> Result<Box<dyn PtySession>, PtyError> {
        Err(PtyError::Unsupported)
    }

    async fn detect_shells(&self) -> Result<Vec<ShellProfile>, PtyError> {
        Ok(Vec::new())
    }
}

impl SecretStore for Unsupported {
    fn store(&self, _key: &str, _secret: &[u8]) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("secret store"))
    }

    fn load(&self, _key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        Err(PlatformError::Unsupported("secret store"))
    }

    fn delete(&self, _key: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported("secret store"))
    }
}

#[async_trait]
impl BiometricAuth for Unsupported {
    async fn is_available(&self) -> bool {
        false
    }

    async fn verify(&self, _reason: &str) -> Result<bool, PlatformError> {
        Err(PlatformError::Unsupported("biometric"))
    }
}
