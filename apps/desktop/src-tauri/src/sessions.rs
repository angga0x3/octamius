//! Live sessions: one task per session, one channel back to the webview.
//!
//! Two rules hold here:
//!
//! 1. **Backpressure is real.** After sending a chunk the pump waits for the
//!    webview to acknowledge that xterm consumed it, with a 2 second ceiling so a
//!    crashed renderer cannot wedge the session forever. Without this, `cat` on a
//!    large file fills the IPC queue faster than the terminal drains it.
//! 2. **The webview cannot choose a program.** Local sessions are opened by
//!    profile id from the detected list, never by path.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lintas_pty::{LocalSession, PtySize};
use lintas_ssh::{Connection, Opener, Session as SshSession, TerminalSize, split_connection};

use crate::sftp_hub::SftpHub;
use crate::tunnels::Tunnels;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Notify, mpsc};

const READ_CHUNK: usize = 16 * 1024;
const ACK_TIMEOUT: Duration = Duration::from_secs(2);

pub enum Input {
    Bytes(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

/// One in-flight chunk per session.
struct Gate {
    acked: AtomicBool,
    notify: Notify,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            acked: AtomicBool::new(false),
            notify: Notify::new(),
        })
    }

    fn ack(&self) {
        self.acked.store(true, Ordering::SeqCst);
        self.notify.notify_one();
    }

    async fn wait(&self) {
        if self.acked.swap(false, Ordering::SeqCst) {
            return;
        }
        let _ = tokio::time::timeout(ACK_TIMEOUT, self.notify.notified()).await;
        self.acked.store(false, Ordering::SeqCst);
    }
}

struct Entry {
    input: mpsc::UnboundedSender<Input>,
    gate: Arc<Gate>,
    /// Present for SSH sessions. Local PTYs have no SSH connection to borrow.
    opener: Option<Opener>,
}

#[derive(Default)]
pub struct Sessions {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Sessions {
    pub fn new() -> Self {
        Self::default()
    }

    fn insert(
        &self,
        id: String,
        input: mpsc::UnboundedSender<Input>,
        gate: Arc<Gate>,
        opener: Option<Opener>,
    ) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.insert(
                id,
                Entry {
                    input,
                    gate,
                    opener,
                },
            );
        }
    }

    /// Cloneable handle for opening extra channels (SFTP) on a live session.
    pub fn opener(&self, id: &str) -> Option<Opener> {
        self.entries
            .lock()
            .ok()
            .and_then(|entries| entries.get(id).and_then(|entry| entry.opener.clone()))
    }

    fn remove(&self, id: &str) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.remove(id);
        }
    }

    pub fn write(&self, id: &str, data: Vec<u8>) -> Result<(), String> {
        let entries = self.entries.lock().map_err(|_| "state sesi rusak")?;
        let entry = entries.get(id).ok_or("sesi tidak dikenal")?;
        entry
            .input
            .send(Input::Bytes(data))
            .map_err(|_| "sesi sudah berakhir".to_string())
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let entries = self.entries.lock().map_err(|_| "state sesi rusak")?;
        let entry = entries.get(id).ok_or("sesi tidak dikenal")?;
        entry
            .input
            .send(Input::Resize { cols, rows })
            .map_err(|_| "sesi sudah berakhir".to_string())
    }

    pub fn close(&self, id: &str) {
        if let Ok(mut entries) = self.entries.lock()
            && let Some(entry) = entries.remove(id)
        {
            // Dropping the sender is the close: every pump exits when its input
            // channel is closed.
            drop(entry);
        }
    }

    pub fn ack(&self, id: &str) {
        if let Ok(entries) = self.entries.lock()
            && let Some(entry) = entries.get(id)
        {
            entry.gate.ack();
        }
    }
}

pub fn spawn_ssh(
    app: AppHandle,
    sessions: Arc<Sessions>,
    tunnels: Arc<Tunnels>,
    sftp: Arc<SftpHub>,
    session: SshSession,
    connection: Connection,
    channel: Channel<InvokeResponseBody>,
) -> String {
    let id = uuid::Uuid::now_v7().to_string();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let gate = Gate::new();

    // One owner for the connection: the driver future holds it and serves SFTP
    // channel requests. The pump keeps a clone so the driver outlives the shell.
    let (opener, driver) = split_connection(connection);
    tauri::async_runtime::spawn(driver);
    sessions.insert(id.clone(), tx, Arc::clone(&gate), Some(opener.clone()));

    let task_id = id.clone();
    tauri::async_runtime::spawn(async move {
        let _opener = opener;
        let (writer, mut output) = session.split();
        loop {
            tokio::select! {
                outgoing = output.recv() => match outgoing {
                    Some(bytes) => {
                        if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                            break;
                        }
                        gate.wait().await;
                    }
                    None => break,
                },
                command = rx.recv() => match command {
                    Some(Input::Bytes(data)) => {
                        if writer.write(&data).await.is_err() {
                            break;
                        }
                    }
                    Some(Input::Resize { cols, rows }) => {
                        let _ = writer
                            .resize(TerminalSize { cols: u32::from(cols), rows: u32::from(rows) })
                            .await;
                    }
                    None => break,
                },
            }
        }
        writer.close().await;
        // The opener is gone, so every listener and cached SFTP client for this
        // session is now dead weight.
        tunnels.stop_session(&task_id);
        sftp.forget(&task_id).await;
        sessions.remove(&task_id);
        let _ = app.emit("session:closed", task_id);
    });

    id
}

pub fn spawn_pty(
    app: AppHandle,
    sessions: Arc<Sessions>,
    mut pty: LocalSession,
    channel: Channel<InvokeResponseBody>,
) -> Result<String, String> {
    let mut reader = pty
        .take_reader()
        .map_err(|error| format!("tidak bisa membaca pty: {error}"))?;

    let id = uuid::Uuid::now_v7().to_string();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let gate = Gate::new();
    sessions.insert(id.clone(), tx, Arc::clone(&gate), None);

    // Blocking reads live on a plain thread; the bounded channel is what stops the
    // reader when the renderer falls behind.
    let (data_tx, mut data_rx) = mpsc::channel::<Vec<u8>>(4);
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; READ_CHUNK];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if data_tx.blocking_send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let task_id = id.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                outgoing = data_rx.recv() => match outgoing {
                    Some(bytes) => {
                        if channel.send(InvokeResponseBody::Raw(bytes)).is_err() {
                            break;
                        }
                        gate.wait().await;
                    }
                    None => break,
                },
                command = rx.recv() => match command {
                    Some(Input::Bytes(data)) => {
                        let _ = pty.write(&data);
                    }
                    Some(Input::Resize { cols, rows }) => {
                        let _ = pty.resize(PtySize { cols, rows });
                    }
                    None => break,
                },
            }
        }
        pty.kill();
        sessions.remove(&task_id);
        let _ = app.emit("session:closed", task_id);
    });

    Ok(id)
}
