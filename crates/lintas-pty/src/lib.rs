//! Local terminal sessions.
//!
//! The Windows implementation uses ConPTY through `portable-pty`. This crate
//! only defines the contract and the shell profile model, so the store, the
//! IPC layer and the UI can be built and tested before the ConPTY backend
//! exists.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub mod backend;

pub use backend::{LocalSession, detect_shells};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
}

impl Default for PtySize {
    fn default() -> Self {
        Self {
            cols: 120,
            rows: 32,
        }
    }
}

impl PtySize {
    /// Terminals cannot be 0x0, and values above these bounds make some shells
    /// misbehave badly enough to hang. Clamp instead of trusting the frontend.
    pub fn clamped(self) -> Self {
        Self {
            cols: self.cols.clamp(1, 1000),
            rows: self.rows.clamp(1, 500),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellKind {
    PowerShell,
    PowerShell7,
    Cmd,
    Wsl,
    GitBash,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellProfile {
    pub id: String,
    pub label: String,
    pub kind: ShellKind,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    /// Distro name for `wsl.exe -d <name>`; None means the default distro.
    pub wsl_distro: Option<String>,
}

impl ShellProfile {
    pub fn new(label: impl Into<String>, kind: ShellKind, program: impl Into<PathBuf>) -> Self {
        let label = label.into();
        Self {
            id: label.to_lowercase().replace(' ', "-"),
            label,
            kind,
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
            wsl_distro: None,
        }
    }
}

#[derive(Debug, Error)]
#[error("pty error: {0}")]
pub enum PtyError {
    #[error("pty error: {0}")]
    Backend(String),
    #[error("this platform has no pty backend compiled in")]
    Unsupported,
    #[error("shell profile is not usable: {0}")]
    InvalidProfile(&'static str),
}

pub type SessionOutput = tokio::sync::mpsc::Receiver<Vec<u8>>;

#[async_trait]
pub trait PtySession: Send {
    async fn write(&mut self, data: &[u8]) -> Result<(), PtyError>;
    async fn resize(&mut self, size: PtySize) -> Result<(), PtyError>;
    /// Takes the output stream once. A second call returns `Backend("already taken")`.
    async fn take_output(&mut self) -> Result<SessionOutput, PtyError>;
    async fn kill(&mut self) -> Result<(), PtyError>;
    fn pid(&self) -> Option<u32>;
}

/// Parses the UTF-16LE output of `wsl.exe -l -q`.
///
/// Reading it as UTF-8 yields a first byte per character followed by NULs,
/// which is why every naive implementation ships distro names like "U\0b\0u\0".
pub fn parse_wsl_list(raw: &[u8]) -> Vec<String> {
    let text = if raw.len() >= 2 && raw[0] != 0 && raw[1] == 0 {
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };

    text.lines()
        .map(|line| line.trim_matches(|c: char| c == '\0' || c.is_whitespace()))
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utf16le_wsl_output() {
        let mut raw = Vec::new();
        for unit in "Ubuntu-22.04\0\r\ndebian\0\r\n".encode_utf16() {
            raw.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(parse_wsl_list(&raw), vec!["Ubuntu-22.04", "debian"]);
    }

    #[test]
    fn parses_utf8_output_as_a_fallback() {
        assert_eq!(
            parse_wsl_list(b"Ubuntu-22.04\ndebian\n\n"),
            vec!["Ubuntu-22.04", "debian"]
        );
    }

    #[test]
    fn terminal_size_is_clamped() {
        assert_eq!(
            PtySize { cols: 0, rows: 0 }.clamped(),
            PtySize { cols: 1, rows: 1 }
        );
        assert_eq!(
            PtySize {
                cols: 9000,
                rows: 9000
            }
            .clamped(),
            PtySize {
                cols: 1000,
                rows: 500
            }
        );
    }
}
