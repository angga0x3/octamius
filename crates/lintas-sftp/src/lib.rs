//! SFTP contract and the pieces that are worth getting right before the
//! transport exists: entry metadata, transfer state, and resume offsets.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// Unix mode as reported by the server; None on servers that omit it.
    pub mode: Option<u32>,
    pub modified_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    Upload,
    Download,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferState {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferJob {
    pub id: Uuid,
    pub direction: TransferDirection,
    pub local_path: String,
    pub remote_path: String,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub state: TransferState,
    /// Byte offset a resumed transfer starts from. Servers vary in whether they
    /// honour `SSH_FXP_OPEN` with append semantics, so the caller verifies the
    /// remote size before resuming.
    pub resume_offset: u64,
}

impl TransferJob {
    pub fn new(
        direction: TransferDirection,
        local_path: impl Into<String>,
        remote_path: impl Into<String>,
        total_bytes: u64,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            direction,
            local_path: local_path.into(),
            remote_path: remote_path.into(),
            total_bytes,
            transferred_bytes: 0,
            state: TransferState::Queued,
            resume_offset: 0,
        }
    }

    pub fn progress(&self) -> f32 {
        if self.total_bytes == 0 {
            return if matches!(self.state, TransferState::Done) {
                1.0
            } else {
                0.0
            };
        }
        (self.transferred_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
    }

    /// Resuming is only safe when the remote file is at least as long as what
    /// we already sent, and never on a completed job.
    pub fn can_resume(&self, remote_size: u64) -> bool {
        matches!(self.state, TransferState::Paused | TransferState::Failed)
            && self.resume_offset > 0
            && remote_size >= self.resume_offset
            && self.resume_offset <= self.total_bytes
    }
}

#[derive(Debug, Error)]
#[error("sftp error: {0}")]
pub enum SftpError {
    #[error("sftp error: {0}")]
    Backend(String),
    #[error("path escapes the session root")]
    PathEscape,
    #[error("server does not support {0}")]
    Unsupported(&'static str),
}

#[async_trait]
pub trait SftpClient: Send {
    async fn list(&mut self, path: &str) -> Result<Vec<FileEntry>, SftpError>;
    async fn stat(&mut self, path: &str) -> Result<FileEntry, SftpError>;
    async fn mkdir(&mut self, path: &str) -> Result<(), SftpError>;
    async fn rename(&mut self, from: &str, to: &str) -> Result<(), SftpError>;
    async fn remove(&mut self, path: &str) -> Result<(), SftpError>;
    async fn chmod(&mut self, path: &str, mode: u32) -> Result<(), SftpError>;
}

/// Rejects remote paths that try to walk above the configured root. The server
/// may still be the authority, but a client that forwards `../../` blindly
/// makes confused-deputy bugs trivial.
pub fn resolve_within(root: &str, requested: &str) -> Result<String, SftpError> {
    if requested.contains('\0') {
        return Err(SftpError::PathEscape);
    }
    let root = root.trim_end_matches('/');
    let mut depth = 0i32;
    let mut parts: Vec<&str> = Vec::new();
    for part in requested.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    depth -= 1;
                }
            }
            other => parts.push(other),
        }
    }
    if depth < 0 {
        return Err(SftpError::PathEscape);
    }
    let joined = parts.join("/");
    Ok(if root.is_empty() {
        format!("/{joined}")
    } else {
        format!("{root}/{joined}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_bounded() {
        let mut job = TransferJob::new(TransferDirection::Upload, "a", "/a", 0);
        assert_eq!(job.progress(), 0.0);
        job.total_bytes = 100;
        job.transferred_bytes = 250;
        assert_eq!(job.progress(), 1.0);
    }

    #[test]
    fn resume_requires_a_matching_remote_size() {
        let mut job = TransferJob::new(TransferDirection::Upload, "a", "/a", 1000);
        job.state = TransferState::Paused;
        job.resume_offset = 400;
        assert!(job.can_resume(400));
        assert!(job.can_resume(900));
        assert!(!job.can_resume(399));
        job.state = TransferState::Done;
        assert!(!job.can_resume(1000));
    }

    #[test]
    fn path_resolution_stays_under_root() {
        assert_eq!(
            resolve_within("/home/u", "docs/a.txt").unwrap(),
            "/home/u/docs/a.txt"
        );
        assert!(resolve_within("/home/u", "../../etc/passwd").is_err());
        assert!(resolve_within("/home/u", "docs/../../etc/passwd").is_err());
    }
}
