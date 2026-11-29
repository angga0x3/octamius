//! One SFTP subsystem per session, reused by every command.
//!
//! A channel per command means an `SSH_FXP_INIT` before every directory listing.
//! On a LAN that is a few milliseconds; on a 300 ms link, clicking through three
//! folders feels broken. This hub keeps one client per session instead.
//!
//! Two rules:
//!
//! 1. **One client, one owner.** The russh client is not `Sync`; every use goes
//!    through an async mutex, so a listing during a large upload waits instead of
//!    interleaving request ids.
//! 2. **A dead channel is thrown away, not retried.** `SessionLost` evicts the
//!    entry so the next call reopens. Anything else (not found, denied) is a
//!    valid answer from a healthy session and must not evict.

use std::collections::HashMap;
use std::sync::Arc;

use lintas_sftp::{RemoteFs, SftpError};
use tokio::sync::Mutex;

use lintas_ssh::Opener;

use crate::commands::CommandError;

#[derive(Default)]
pub struct SftpHub {
    sessions: Mutex<HashMap<String, Arc<Mutex<RemoteFs>>>>,
}

impl SftpHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn get(
        &self,
        session_id: &str,
        opener: Opener,
    ) -> Result<Arc<Mutex<RemoteFs>>, CommandError> {
        if let Some(existing) = self.sessions.lock().await.get(session_id).cloned() {
            return Ok(existing);
        }

        let stream = opener
            .open_subsystem("sftp")
            .await
            .map_err(|error| CommandError::new("sftp", format!("sftp tidak tersedia: {error}")))?;
        let opened = Arc::new(Mutex::new(RemoteFs::open(stream).await?));

        // Two commands can race here; whoever inserted first wins and the loser's
        // client is dropped, which closes its channel.
        let mut map = self.sessions.lock().await;
        Ok(map.entry(session_id.to_string()).or_insert(opened).clone())
    }

    /// Drops the cached client after a channel-level failure.
    pub async fn evict(&self, session_id: &str, error: &SftpError) {
        if is_fatal(error) {
            self.sessions.lock().await.remove(session_id);
        }
    }

    pub async fn forget(&self, session_id: &str) {
        self.sessions.lock().await.remove(session_id);
    }
}

/// Only a dead channel invalidates the cache. A missing file or a denied
/// directory is a healthy answer and must keep the client.
fn is_fatal(error: &SftpError) -> bool {
    matches!(error, SftpError::SessionLost | SftpError::SessionClosed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_channel_failures_evict_the_client() {
        assert!(is_fatal(&SftpError::SessionLost));
        assert!(is_fatal(&SftpError::SessionClosed));
        assert!(!is_fatal(&SftpError::NotFound("nope".into())));
        assert!(!is_fatal(&SftpError::Denied("nope".into())));
        assert!(!is_fatal(&SftpError::PathEscape));
        assert!(!is_fatal(&SftpError::Backend("nope".into())));
        assert!(!is_fatal(&SftpError::Unsupported("nope")));
    }

    #[tokio::test]
    async fn forgetting_an_unknown_session_is_a_no_op() {
        let hub = SftpHub::new();
        hub.forget("sess-1").await;
        hub.evict("sess-1", &SftpError::SessionLost).await;
        assert!(hub.sessions.lock().await.is_empty());
    }
}
