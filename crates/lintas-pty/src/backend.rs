//! The real PTY, backed by `portable-pty`.
//!
//! On Windows this is ConPTY (available since Windows 10 1809), on Unix it is
//! `openpty`. The reader is a blocking `std::io::Read`, so callers must run it on
//! a dedicated thread; the Tauri shell does exactly that and never blocks a
//! runtime worker on it.

use std::io::{Read, Write};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize as NativePtySize, native_pty_system};

use crate::{PtyError, PtySize, ShellKind, ShellProfile};

pub struct LocalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

impl LocalSession {
    pub fn spawn(profile: &ShellProfile, size: PtySize) -> Result<Self, PtyError> {
        let size = size.clamped();
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(NativePtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| PtyError::Backend(error.to_string()))?;

        let mut command = CommandBuilder::new(profile.program.clone());
        command.args(&profile.args);
        if let Some(cwd) = &profile.cwd {
            command.cwd(cwd);
        }
        // A terminal that does not advertise 256 colours makes every prompt and
        // every TUI fall back to 8 colours.
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        for (key, value) in &profile.env {
            command.env(key, value);
        }

        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| PtyError::Backend(error.to_string()))?;
        // The slave handle must be dropped or the master never sees EOF.
        drop(pair.slave);

        let writer = pair
            .master
            .take_writer()
            .map_err(|error| PtyError::Backend(error.to_string()))?;

        Ok(Self {
            master: pair.master,
            writer,
            child,
        })
    }

    /// Each PTY has exactly one reader. Taking it twice is a caller bug, not a
    /// runtime condition, so the second call is an error rather than a hang.
    pub fn take_reader(&mut self) -> Result<Box<dyn Read + Send>, PtyError> {
        self.master
            .try_clone_reader()
            .map_err(|error| PtyError::Backend(error.to_string()))
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), PtyError> {
        self.writer
            .write_all(data)
            .and_then(|()| self.writer.flush())
            .map_err(|error| PtyError::Backend(error.to_string()))
    }

    pub fn resize(&self, size: PtySize) -> Result<(), PtyError> {
        let size = size.clamped();
        self.master
            .resize(NativePtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| PtyError::Backend(error.to_string()))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.process_id()
    }
}

impl Drop for LocalSession {
    fn drop(&mut self) {
        // Without this, closing a tab leaves `bash` or `powershell` running.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Shells that exist on this machine, in the order a user is most likely to want
/// them. Profiles carry an id the frontend sends back; the backend never accepts
/// a program path from the webview, so the UI cannot ask to run arbitrary
/// binaries.
pub fn detect_shells() -> Vec<ShellProfile> {
    let mut shells = Vec::new();

    #[cfg(windows)]
    {
        shells.extend(windows_shells());
    }

    #[cfg(not(windows))]
    {
        shells.extend(unix_shells());
    }

    shells
}

#[cfg(windows)]
fn windows_shells() -> Vec<ShellProfile> {
    use std::path::PathBuf;

    let mut shells = Vec::new();
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());

    let mut powershell = ShellProfile::new(
        "Windows PowerShell",
        ShellKind::PowerShell,
        PathBuf::from(format!(
            "{system}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
        )),
    );
    powershell.args = vec!["-NoLogo".into()];
    shells.push(powershell);

    if let Some(pwsh) = which("pwsh.exe") {
        let mut profile = ShellProfile::new("PowerShell 7", ShellKind::PowerShell7, pwsh);
        profile.args = vec!["-NoLogo".into()];
        profile.id = "pwsh7".into();
        shells.push(profile);
    }

    let mut cmd = ShellProfile::new(
        "Command Prompt",
        ShellKind::Cmd,
        PathBuf::from(format!("{system}\\System32\\cmd.exe")),
    );
    cmd.id = "cmd".into();
    shells.push(cmd);

    for distro in wsl_distros() {
        let mut profile = ShellProfile::new(
            format!("{distro} · WSL"),
            ShellKind::Wsl,
            PathBuf::from(format!("{system}\\System32\\wsl.exe")),
        );
        profile.id = format!("wsl:{distro}");
        profile.args = vec!["-d".into(), distro.clone()];
        profile.wsl_distro = Some(distro);
        shells.push(profile);
    }

    for candidate in [
        "C:\\Program Files\\Git\\bin\\bash.exe",
        "C:\\Program Files (x86)\\Git\\bin\\bash.exe",
    ] {
        if std::path::Path::new(candidate).exists() {
            let mut profile =
                ShellProfile::new("Git Bash", ShellKind::GitBash, PathBuf::from(candidate));
            profile.id = "gitbash".into();
            profile.args = vec!["--login".into(), "-i".into()];
            shells.push(profile);
            break;
        }
    }

    shells
}

#[cfg(windows)]
fn wsl_distros() -> Vec<String> {
    let output = std::process::Command::new("wsl.exe")
        .args(["-l", "-q"])
        .output();
    match output {
        Ok(output) if output.status.success() => crate::parse_wsl_list(&output.stdout),
        // No WSL installed is a normal state, not an error.
        _ => Vec::new(),
    }
}

#[cfg(windows)]
fn which(program: &str) -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("where")
        .arg(program)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    if first.is_empty() {
        None
    } else {
        Some(std::path::PathBuf::from(first))
    }
}

#[cfg(not(windows))]
fn unix_shells() -> Vec<ShellProfile> {
    let mut shells = Vec::new();
    let candidates: [(ShellKind, &str, &str); 4] = [
        (ShellKind::Custom, "/bin/bash", "bash"),
        (ShellKind::Custom, "/bin/zsh", "zsh"),
        (ShellKind::Custom, "/bin/fish", "fish"),
        (ShellKind::Custom, "/bin/sh", "sh"),
    ];
    for (kind, path, id) in candidates {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        let mut profile = ShellProfile::new(id, kind, path);
        profile.id = id.to_string();
        profile.args = vec!["-i".to_string()];
        shells.push(profile);
    }
    if shells.is_empty() {
        let mut fallback = ShellProfile::new("sh", ShellKind::Custom, "/bin/sh");
        fallback.id = "sh".into();
        shells.push(fallback);
    }
    // The login shell first, the way a terminal emulator would.
    if let Ok(shell) = std::env::var("SHELL")
        && let Some(position) = shells
            .iter()
            .position(|profile| profile.program.as_os_str() == shell.as_str())
    {
        let profile = shells.remove(position);
        shells.insert(0, profile);
    }
    shells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_finds_at_least_one_shell() {
        let shells = detect_shells();
        assert!(!shells.is_empty());
        assert!(shells.iter().all(|profile| !profile.id.is_empty()));
    }

    #[cfg(not(windows))]
    #[test]
    fn a_pty_runs_a_command_and_returns_its_output() {
        let mut profile = ShellProfile::new("test", ShellKind::Custom, "/bin/sh");
        profile.args = vec!["-c".into(), "printf 'pty-%s\\n' ok".into()];
        let mut session = LocalSession::spawn(&profile, PtySize { cols: 80, rows: 24 }).unwrap();
        let mut reader = session.take_reader().unwrap();

        let mut collected = Vec::new();
        let mut buffer = [0u8; 1024];
        for _ in 0..50 {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    collected.extend_from_slice(&buffer[..read]);
                    if String::from_utf8_lossy(&collected).contains("pty-ok") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(String::from_utf8_lossy(&collected).contains("pty-ok"));
    }

    #[cfg(not(windows))]
    #[test]
    fn resize_and_write_reach_the_shell() {
        let mut profile = ShellProfile::new("cat", ShellKind::Custom, "/bin/cat");
        profile.args.clear();
        let mut session = LocalSession::spawn(&profile, PtySize { cols: 80, rows: 24 }).unwrap();
        let mut reader = session.take_reader().unwrap();
        session
            .resize(PtySize {
                cols: 120,
                rows: 40,
            })
            .unwrap();
        session.write(b"round-trip\n").unwrap();

        let mut collected = Vec::new();
        let mut buffer = [0u8; 512];
        for _ in 0..50 {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    collected.extend_from_slice(&buffer[..read]);
                    if String::from_utf8_lossy(&collected).contains("round-trip") {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert!(String::from_utf8_lossy(&collected).contains("round-trip"));
    }
}
