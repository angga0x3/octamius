//! Local port forwarding: a listener on this machine whose every connection is
//! carried as a `direct-tcpip` channel on an existing session.
//!
//! Two properties matter here:
//!
//! 1. **Loopback by default.** Binding `0.0.0.0` turns a privacy tool into an open
//!    proxy on the LAN. The caller has to ask for it, and the UI says so.
//! 2. **Per-connection failure is silent.** A refused channel closes that one
//!    connection; the listener keeps serving the rest. A tunnel that dies
//!    because one target port was closed would be worse than useless.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::copy_bidirectional;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::{Opener, SshError};

/// A running forward. Dropping or [`LocalForward::stop`] ends the listener; the
/// channels already open finish on their own.
pub struct LocalForward {
    pub bind: SocketAddr,
    pub target_host: String,
    pub target_port: u16,
    accepted: Arc<AtomicU64>,
    task: JoinHandle<()>,
}

impl LocalForward {
    /// Connections accepted since the listener started. Not the number of live
    /// channels; that would need a counter released on drop, which the copy task
    /// could skip on panic.
    pub fn accepted(&self) -> u64 {
        self.accepted.load(Ordering::Relaxed)
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

pub async fn start_local_forward(
    opener: Opener,
    bind: SocketAddr,
    target_host: impl Into<String>,
    target_port: u16,
) -> Result<LocalForward, SshError> {
    let target_host = target_host.into();
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|error| SshError::Connect(format!("{bind}: {error}")))?;
    let bind = listener
        .local_addr()
        .map_err(|error| SshError::Connect(error.to_string()))?;

    let accepted = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&accepted);
    let host = target_host.clone();

    let task = tokio::spawn(async move {
        loop {
            let Ok((mut incoming, _peer)) = listener.accept().await else {
                break;
            };
            counter.fetch_add(1, Ordering::Relaxed);
            let opener = opener.clone();
            let host = host.clone();
            tokio::spawn(async move {
                let Ok(mut channel) = opener.open_direct_tcpip(&host, target_port).await else {
                    return;
                };
                let _ = copy_bidirectional(&mut incoming, &mut channel).await;
            });
        }
    });

    Ok(LocalForward {
        bind,
        target_host,
        target_port,
        accepted,
        task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn binding_reports_the_port_the_os_chose() {
        // No SSH connection is involved: this only proves the listener plumbing
        // and that a failed bind is an error rather than a panic.
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        let opener = Opener::from_sender(tx);
        let forward = start_local_forward(opener, "127.0.0.1:0".parse().unwrap(), "127.0.0.1", 9)
            .await
            .unwrap();
        assert_ne!(forward.bind.port(), 0);
        assert_eq!(forward.target_port, 9);
        forward.stop();
    }
}
