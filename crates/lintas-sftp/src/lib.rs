//! SFTP client. One `RemoteFs` is one subsystem channel and one file descriptor
//! arena; a new one per operation is cheap, but keeping one per panel keeps the
//! directory listing and the transfers on the same session.

use std::path::Path;

use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileType, StatusCode};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

const COPY_BUFFER: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// Unix mode as reported by the server; None when the server omits the mode.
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
pub enum SftpError {
    #[error("sftp: {0}")]
    Backend(String),
    #[error("tidak ada: {0}")]
    NotFound(String),
    #[error("ditolak server: {0}")]
    Denied(String),
    #[error("path keluar dari akar sesi")]
    PathEscape,
    #[error("server tidak mendukung {0}")]
    Unsupported(&'static str),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("sesi SSH sudah berakhir")]
    SessionClosed,
    /// The subsystem channel is gone. Distinct from a server-side refusal: the
    /// cached client must be thrown away, not the file.
    #[error("kanal SFTP terputus")]
    SessionLost,
}

/// Rejects remote paths that try to walk above the configured root. The server
/// may still be the authority, but a client that forwards `../../` blindly
/// makes confused-deputy bugs trivial. Passing `/` as the root normalises an
/// absolute path without allowing it above `/`.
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

/// Normalises a user-typed absolute path. Relative input is taken as relative to
/// the root, never to whatever the process happens to be sitting in.
pub fn absolute(path: &str) -> Result<String, SftpError> {
    resolve_within("/", path)
}

pub struct RemoteFs {
    inner: SftpSession,
}

impl RemoteFs {
    pub async fn open<S>(stream: S) -> Result<Self, SftpError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let inner = SftpSession::new(stream)
            .await
            .map_err(|error| SftpError::Backend(error.to_string()))?;
        Ok(Self { inner })
    }

    pub async fn list(&self, path: &str) -> Result<Vec<FileEntry>, SftpError> {
        let path = absolute(path)?;
        let mut entries = Vec::new();
        let mut dir = self.inner.read_dir(path.clone()).await.map_err(map_error)?;
        for entry in dir.by_ref() {
            let name = entry.file_name().to_string();
            if name == "." || name == ".." {
                continue;
            }
            let metadata = entry.metadata();
            let child = if path.ends_with('/') {
                format!("{path}{name}")
            } else {
                format!("{path}/{name}")
            };
            entries.push(FileEntry {
                name,
                path: child,
                kind: kind_of(metadata.file_type()),
                size: metadata.len(),
                mode: mode_of(&metadata),
                modified_at: metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|since| since.as_millis() as i64),
            });
        }
        // Directories first, then case-insensitive name. A browser that sorts
        // differently from the platform it runs on is a small betrayal.
        entries.sort_by(|a, b| {
            let dir_order = (a.kind != EntryKind::Directory).cmp(&(b.kind != EntryKind::Directory));
            dir_order.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    pub async fn stat(&self, path: &str) -> Result<FileEntry, SftpError> {
        let path = absolute(path)?;
        let metadata = self
            .inner
            .symlink_metadata(path.clone())
            .await
            .map_err(map_error)?;
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        Ok(FileEntry {
            name,
            path,
            kind: kind_of(metadata.file_type()),
            size: metadata.len(),
            mode: mode_of(&metadata),
            modified_at: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| since.as_millis() as i64),
        })
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), SftpError> {
        self.inner
            .create_dir(absolute(path)?)
            .await
            .map_err(map_error)
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), SftpError> {
        self.inner
            .rename(absolute(from)?, absolute(to)?)
            .await
            .map_err(map_error)
    }

    pub async fn remove(&self, path: &str, directory: bool) -> Result<(), SftpError> {
        let path = absolute(path)?;
        if directory {
            self.inner.remove_dir(path).await.map_err(map_error)
        } else {
            self.inner.remove_file(path).await.map_err(map_error)
        }
    }

    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), SftpError> {
        use russh_sftp::protocol::FileAttributes;
        // v3 transmits the mode as a plain u32; the protocol module's FileMode is
        // a bitflags wrapper with no lossless conversion back out.
        let attributes = FileAttributes {
            permissions: Some(mode),
            ..FileAttributes::default()
        };
        self.inner
            .set_metadata(absolute(path)?, attributes)
            .await
            .map_err(map_error)
    }

    /// Reads a whole file. Only for files small enough to hold in memory; the
    /// terminal, not this, is the path for anything large.
    pub async fn read(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, SftpError> {
        let mut file = self.inner.open(absolute(path)?).await.map_err(map_error)?;
        let mut buffer = Vec::new();
        let mut chunk = vec![0u8; COPY_BUFFER.min(max_bytes.max(1))];
        loop {
            let read = file.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            if buffer.len() + read > max_bytes {
                return Err(SftpError::Backend(format!(
                    "berkas lebih besar dari {max_bytes} byte"
                )));
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        Ok(buffer)
    }

    pub async fn write(&self, path: &str, data: &[u8]) -> Result<(), SftpError> {
        let mut file = self
            .inner
            .create(absolute(path)?)
            .await
            .map_err(map_error)?;
        file.write_all(data).await?;
        file.sync_all().await.map_err(map_error)
    }

    /// Streams the remote file to `local`, reporting bytes as they land. The
    /// partial file is removed on failure so a retry never resumes from a
    /// truncated body by accident.
    pub async fn download(
        &self,
        remote: &str,
        local: &Path,
        progress: &mut impl FnMut(u64),
    ) -> Result<u64, SftpError> {
        let mut source = self
            .inner
            .open(absolute(remote)?)
            .await
            .map_err(map_error)?;
        let mut sink = tokio::fs::File::create(local).await?;

        let mut written = 0u64;
        let mut buffer = vec![0u8; COPY_BUFFER];
        loop {
            let read = match source.read(&mut buffer).await {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) => {
                    drop(sink);
                    let _ = tokio::fs::remove_file(local).await;
                    return Err(error.into());
                }
            };
            if let Err(error) = sink.write_all(&buffer[..read]).await {
                drop(sink);
                let _ = tokio::fs::remove_file(local).await;
                return Err(error.into());
            }
            written += read as u64;
            progress(written);
        }
        sink.sync_all().await?;
        Ok(written)
    }

    pub async fn upload(
        &self,
        local: &Path,
        remote: &str,
        progress: &mut impl FnMut(u64),
    ) -> Result<u64, SftpError> {
        let mut source = tokio::fs::File::open(local).await?;
        let mut sink = self
            .inner
            .create(absolute(remote)?)
            .await
            .map_err(map_error)?;

        let mut written = 0u64;
        let mut buffer = vec![0u8; COPY_BUFFER];
        loop {
            let read = source.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            sink.write_all(&buffer[..read]).await?;
            written += read as u64;
            progress(written);
        }
        sink.sync_all().await.map_err(map_error)?;
        Ok(written)
    }

    pub async fn close(&self) {
        let _ = self.inner.close().await;
    }
}

fn kind_of(kind: FileType) -> EntryKind {
    match kind {
        FileType::Dir => EntryKind::Directory,
        FileType::File => EntryKind::File,
        FileType::Symlink => EntryKind::Symlink,
        FileType::Other => EntryKind::Other,
    }
}

fn mode_of(metadata: &russh_sftp::client::fs::Metadata) -> Option<u32> {
    let permissions = metadata.permissions();
    let mut mode = 0u32;
    for (bit, set) in [
        (0o400, permissions.owner_read),
        (0o200, permissions.owner_write),
        (0o100, permissions.owner_exec),
        (0o040, permissions.group_read),
        (0o020, permissions.group_write),
        (0o010, permissions.group_exec),
        (0o004, permissions.other_read),
        (0o002, permissions.other_write),
        (0o001, permissions.other_exec),
    ] {
        if set {
            mode |= bit;
        }
    }
    (mode != 0).then_some(mode)
}

fn map_error(error: russh_sftp::client::error::Error) -> SftpError {
    use russh_sftp::client::error::Error as ClientError;
    match &error {
        ClientError::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => SftpError::NotFound(status.error_message.clone()),
            StatusCode::PermissionDenied => SftpError::Denied(status.error_message.clone()),
            _ => SftpError::Backend(error.to_string()),
        },
        // These mean the channel died: a dropped reply receiver, an out-of-order
        // packet, or a socket error. The caller should reopen, not retry.
        ClientError::IO(_) | ClientError::UnexpectedBehavior(_) | ClientError::UnexpectedPacket => {
            SftpError::SessionLost
        }
        ClientError::Timeout => SftpError::Backend("server tidak menjawab".into()),
        ClientError::Limited(message) => SftpError::Backend(message.clone()),
    }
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

    #[test]
    fn absolute_paths_normalise_without_climbing_above_root() {
        assert_eq!(absolute("/srv/www/").unwrap(), "/srv/www");
        assert_eq!(absolute("/srv/./www").unwrap(), "/srv/www");
        assert_eq!(absolute("/srv/www/..").unwrap(), "/srv");
        assert!(absolute("/..").is_err());
        assert!(absolute("/a/\0/b").is_err());
    }
}
