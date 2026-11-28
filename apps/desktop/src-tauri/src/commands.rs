use std::sync::Arc;

use async_trait::async_trait;
use lintas_core::{AuthMethod, GroupId, Host, HostId};
use lintas_pty::{LocalSession, PtySize, ShellKind, detect_shells};
use lintas_store::HostFilter;
use lintas_store::repo::groups::{GroupDefaults, GroupRepo};
use lintas_store::repo::hosts::HostRepo;
use lintas_ssh::{
    AuthMaterial, ConnectRequest, Connection, Endpoint, Engine, EngineConfig, Hop,
    HostKeyFingerprint, KnownHostVerdict, KnownHostVerifier, SshError, TerminalSize,
    UnknownHostPolicy,
};
use lintas_store::repo::known_hosts::KnownHostRepo;
use lintas_store::repo::vault_keys::VaultKeyRepo;
use lintas_vault::{KdfParams, Vault};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

use crate::sessions::{Sessions, spawn_pty, spawn_ssh};
use crate::state::AppState;

pub type CmdResult<T> = Result<T, CommandError>;

/// Serializable error. The frontend switches on `code`, never on the message,
/// so wording can change without breaking behaviour.
#[derive(Debug, Serialize)]
pub struct CommandError {
    pub code: String,
    pub message: String,
    /// Present for host key failures: the UI needs the fingerprint to ask the
    /// user, and re-deriving it would mean connecting twice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presented: Option<HostKeyDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyDto {
    pub key_type: String,
    pub sha256: String,
    pub public_key: String,
}

impl From<&HostKeyFingerprint> for HostKeyDto {
    fn from(key: &HostKeyFingerprint) -> Self {
        Self {
            key_type: key.key_type.clone(),
            sha256: key.sha256.clone(),
            public_key: key.public_key.clone(),
        }
    }
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            presented: None,
        }
    }
}

impl From<SshError> for CommandError {
    fn from(error: SshError) -> Self {
        match error {
            SshError::HostKeyUnknown { presented } => Self {
                code: "host_key_unknown".into(),
                message: "host key belum dikenal".into(),
                presented: Some(HostKeyDto::from(presented.as_ref())),
            },
            SshError::HostKeyChanged { presented, stored } => Self {
                code: "host_key_changed".into(),
                message: format!("host key berubah, tersimpan {}", stored.sha256),
                presented: Some(HostKeyDto::from(presented.as_ref())),
            },
            SshError::AuthFailed => Self::new("auth_failed", "autentikasi ditolak server"),
            SshError::Unsupported(what) => {
                Self::new("unsupported", format!("belum didukung: {what}"))
            }
            other => Self::new("ssh", other.to_string()),
        }
    }
}

impl From<lintas_store::StoreError> for CommandError {
    fn from(error: lintas_store::StoreError) -> Self {
        Self::new("store", error.to_string())
    }
}

impl From<lintas_vault::VaultError> for CommandError {
    fn from(error: lintas_vault::VaultError) -> Self {
        let code = match &error {
            lintas_vault::VaultError::UnlockFailed => "bad_password",
            lintas_vault::VaultError::KdfParams(_) => "bad_password",
            _ => "vault",
        };
        Self::new(code, error.to_string())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatusDto {
    pub initialised: bool,
    pub unlocked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedVaultDto {
    /// Returned exactly once, to be shown and written down. Never persisted in
    /// plaintext and never logged.
    pub recovery_phrase: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostDto {
    pub id: String,
    pub group_id: Option<String>,
    pub label: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub auth_method: String,
    pub tags: Vec<String>,
    pub jump_host_ids: Vec<String>,
    pub last_connected_at: Option<i64>,
}

impl From<&Host> for HostDto {
    fn from(host: &Host) -> Self {
        Self {
            id: host.id.to_string(),
            group_id: host.group_id.map(|id| id.to_string()),
            label: host.label.clone(),
            hostname: host.hostname.clone(),
            port: host.port,
            username: host.username.clone(),
            auth_method: auth_str(host.auth_method).to_string(),
            tags: host.tags.clone(),
            jump_host_ids: host.jump_hosts.iter().map(ToString::to_string).collect(),
            last_connected_at: host.last_connected_at,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInputDto {
    pub id: Option<String>,
    pub group_id: Option<String>,
    pub label: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub auth_method: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub jump_host_ids: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupDto {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub code: String,
    pub color: String,
    pub sort_order: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInputDto {
    pub name: String,
    pub code: String,
    pub color: String,
}

fn auth_str(method: AuthMethod) -> &'static str {
    match method {
        AuthMethod::Password => "password",
        AuthMethod::Key => "key",
        AuthMethod::Agent => "agent",
        AuthMethod::KeyboardInteractive => "keyboard_interactive",
        AuthMethod::Prompt => "prompt",
    }
}

fn parse_auth(value: &str) -> CmdResult<AuthMethod> {
    Ok(match value {
        "password" => AuthMethod::Password,
        "key" => AuthMethod::Key,
        "agent" => AuthMethod::Agent,
        "keyboard_interactive" => AuthMethod::KeyboardInteractive,
        "prompt" => AuthMethod::Prompt,
        other => {
            return Err(CommandError::new(
                "bad_input",
                format!("metode autentikasi tidak dikenal: {other}"),
            ));
        }
    })
}

fn bad_input(message: impl Into<String>) -> CommandError {
    CommandError::new("bad_input", message)
}

#[tauri::command]
pub async fn vault_status(state: State<'_, AppState>) -> CmdResult<VaultStatusDto> {
    let repo = VaultKeyRepo::new(state.db.pool());
    Ok(VaultStatusDto {
        initialised: repo.is_initialized().await?,
        unlocked: state.is_unlocked(),
    })
}

#[tauri::command]
pub async fn vault_create(
    state: State<'_, AppState>,
    password: String,
) -> CmdResult<CreatedVaultDto> {
    let repo = VaultKeyRepo::new(state.db.pool());
    if repo.is_initialized().await? {
        return Err(CommandError::new("already_initialised", "vault sudah ada"));
    }
    if state.is_unlocked() {
        return Err(CommandError::new("already_unlocked", "vault sudah terbuka"));
    }

    // Argon2id at 64 MiB must not run on an async worker thread.
    let password = Zeroizing::new(password);
    let created = tokio::task::spawn_blocking(move || {
        Vault::create(&password, KdfParams::default())
    })
    .await
    .map_err(|_| CommandError::new("vault", "pembuatan vault gagal"))??;

    let (vault, material, recovery) = created;
    let recovery_blob = vault.wrap_for_recovery(&recovery)?;
    repo.install(&material).await?;
    repo.store_recovery(&recovery_blob).await?;
    let phrase = recovery.phrase();
    state.set_vault(Some(vault));

    Ok(CreatedVaultDto {
        recovery_phrase: phrase,
    })
}

#[tauri::command]
pub async fn vault_unlock(state: State<'_, AppState>, password: String) -> CmdResult<()> {
    let repo = VaultKeyRepo::new(state.db.pool());
    let material = repo
        .load_active()
        .await?
        .ok_or_else(|| CommandError::new("not_initialised", "vault belum dibuat"))?;

    let password = Zeroizing::new(password);
    let vault = tokio::task::spawn_blocking(move || Vault::unlock(&password, &material))
        .await
        .map_err(|_| CommandError::new("vault", "unlock gagal"))??;

    state.set_vault(Some(vault));
    Ok(())
}

#[tauri::command]
pub async fn vault_lock(state: State<'_, AppState>) -> CmdResult<()> {
    state.set_vault(None);
    Ok(())
}

#[tauri::command]
pub async fn groups_list(state: State<'_, AppState>) -> CmdResult<Vec<GroupDto>> {
    state.with_vault(|_| ())?;
    let repo = GroupRepo::new(state.db.pool());
    Ok(repo
        .list()
        .await?
        .into_iter()
        .map(|group| GroupDto {
            id: group.id.to_string(),
            parent_id: group.parent_id.map(|id| id.to_string()),
            name: group.name,
            code: group.code,
            color: group.color,
            sort_order: group.sort_order,
        })
        .collect())
}

#[tauri::command]
pub async fn group_create(
    state: State<'_, AppState>,
    input: GroupInputDto,
) -> CmdResult<GroupDto> {
    state.with_vault(|_| ())?;
    let repo = GroupRepo::new(state.db.pool());
    let group = repo
        .create(None, &input.name, &input.code, &input.color, &GroupDefaults::default())
        .await?;
    Ok(GroupDto {
        id: group.id.to_string(),
        parent_id: None,
        name: group.name,
        code: group.code,
        color: group.color,
        sort_order: group.sort_order,
    })
}

#[tauri::command]
pub async fn hosts_list(state: State<'_, AppState>, query: Option<String>) -> CmdResult<Vec<HostDto>> {
    state.with_vault(|_| ())?;
    let repo = HostRepo::new(state.db.pool());
    let hosts = repo
        .list(&HostFilter {
            query,
            limit: 500,
            ..HostFilter::default()
        })
        .await?;
    Ok(hosts.iter().map(HostDto::from).collect())
}

#[tauri::command]
pub async fn host_upsert(state: State<'_, AppState>, input: HostInputDto) -> CmdResult<HostDto> {
    state.with_vault(|_| ())?;
    let repo = HostRepo::new(state.db.pool());

    let id = match input.id.as_deref() {
        Some(raw) => HostId::parse(raw).map_err(|_| bad_input("id host tidak valid"))?,
        None => HostId::new(),
    };

    let previous = repo.get(id).await.ok();
    let mut host = Host::new(&input.label, &input.hostname);
    host.id = id;
    host.port = input.port;
    host.username = input.username.filter(|value| !value.trim().is_empty());
    host.auth_method = parse_auth(&input.auth_method)?;
    host.group_id = match input.group_id.as_deref() {
        Some(raw) if !raw.is_empty() => {
            Some(GroupId::parse(raw).map_err(|_| bad_input("line tidak valid"))?)
        }
        _ => None,
    };
    host.tags = input
        .tags
        .into_iter()
        .map(|tag| tag.trim().to_string())
        .filter(|tag| !tag.is_empty())
        .collect();
    host.jump_hosts = input
        .jump_host_ids
        .iter()
        .map(|raw| HostId::parse(raw).map_err(|_| bad_input("jump host tidak valid")))
        .collect::<CmdResult<Vec<_>>>()?;

    if let Some(previous) = previous {
        host.created_at = previous.created_at;
        host.last_connected_at = previous.last_connected_at;
        host.options = previous.options;
        host.key_id = previous.key_id;
        host.identity_id = previous.identity_id;
    }

    repo.upsert(&host).await?;
    Ok(HostDto::from(&host))
}

#[tauri::command]
pub async fn host_delete(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.with_vault(|_| ())?;
    let id = HostId::parse(&id).map_err(|_| bad_input("id host tidak valid"))?;
    HostRepo::new(state.db.pool()).soft_delete(id).await?;
    Ok(())
}
/// Known hosts, backed by the same SQLite table the UI shows.
struct StoreKnownHosts {
    pool: lintas_store::SqlitePool,
}

#[async_trait]
impl KnownHostVerifier for StoreKnownHosts {
    async fn check(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<KnownHostVerdict, SshError> {
        let repo = KnownHostRepo::new(&self.pool);
        match repo
            .active_fingerprint(host, port, &presented.key_type)
            .await
        {
            Ok(Some(fingerprint)) if fingerprint == presented.sha256 => Ok(KnownHostVerdict::Match),
            Ok(Some(fingerprint)) => Ok(KnownHostVerdict::Changed {
                presented: presented.clone(),
                stored: HostKeyFingerprint {
                    key_type: presented.key_type.clone(),
                    sha256: fingerprint,
                    public_key: String::new(),
                },
            }),
            Ok(None) => Ok(KnownHostVerdict::Unknown {
                presented: presented.clone(),
            }),
            Err(error) => Err(SshError::Connect(format!("known_hosts: {error}"))),
        }
    }

    async fn accept(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<(), SshError> {
        KnownHostRepo::new(&self.pool)
            .accept(host, port, &presented.key_type, &presented.public_key, &presented.sha256)
            .await
            .map_err(|error| SshError::Connect(error.to_string()))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellProfileDto {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub program: String,
}

fn shell_kind(kind: ShellKind) -> &'static str {
    match kind {
        ShellKind::PowerShell => "powershell",
        ShellKind::PowerShell7 => "powershell7",
        ShellKind::Cmd => "cmd",
        ShellKind::Wsl => "wsl",
        ShellKind::GitBash => "gitbash",
        ShellKind::Custom => "custom",
    }
}

/// Shells on this machine. The ids returned here are the only thing the frontend
/// may ask to run.
#[tauri::command]
pub async fn shells_list() -> CmdResult<Vec<ShellProfileDto>> {
    Ok(detect_shells()
        .into_iter()
        .map(|profile| ShellProfileDto {
            id: profile.id,
            label: profile.label,
            kind: shell_kind(profile.kind).to_string(),
            program: profile.program.display().to_string(),
        })
        .collect())
}

#[tauri::command]
pub async fn session_open_local(
    app: AppHandle,
    sessions: State<'_, Arc<Sessions>>,
    profile_id: String,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
) -> CmdResult<String> {
    let profile = detect_shells()
        .into_iter()
        .find(|profile| profile.id == profile_id)
        .ok_or_else(|| CommandError::new("unknown_profile", "profil shell tidak dikenal"))?;

    let pty = LocalSession::spawn(&profile, PtySize { cols, rows })
        .map_err(|error| CommandError::new("pty", error.to_string()))?;

    spawn_pty(app, Arc::clone(sessions.inner()), pty, on_data)
        .map_err(|error| CommandError::new("pty", error))
}

// The argument list is the IPC contract; grouping it into a struct would only move
// the same fields into a struct the frontend also has to learn.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn session_open_ssh(
    app: AppHandle,
    state: State<'_, AppState>,
    sessions: State<'_, Arc<Sessions>>,
    host_id: String,
    cols: u16,
    rows: u16,
    password: Option<String>,
    on_data: Channel<InvokeResponseBody>,
) -> CmdResult<String> {
    // A locked vault must not be able to start a session: the whole point of the
    // lock is that credentials are gone from memory.
    state.with_vault(|_| ())?;

    let id = HostId::parse(&host_id).map_err(|_| bad_input("id host tidak valid"))?;
    let (session, connection) = connect_ssh(&state.db, id, cols, rows, password).await?;

    Ok(spawn_ssh(
        app,
        Arc::clone(sessions.inner()),
        session,
        connection,
        on_data,
    ))
}

/// The connection path the command uses, without any Tauri types, so it can be
/// tested against a real sshd.
pub(crate) async fn connect_ssh(
    db: &lintas_store::Database,
    id: HostId,
    cols: u16,
    rows: u16,
    password: Option<String>,
) -> CmdResult<(lintas_ssh::Session, Connection)> {
    let host = HostRepo::new(db.pool()).get(id).await?;

    if !host.jump_hosts.is_empty() {
        return Err(CommandError::new(
            "jump_unsupported",
            "jump host sudah tersimpan tapi belum bisa dipakai dari antarmuka",
        ));
    }

    let username = host
        .username
        .clone()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| CommandError::new("username_required", "host belum punya username"))?;

    let secret = match host.auth_method {
        AuthMethod::Password | AuthMethod::Prompt => password
            .filter(|value| !value.is_empty())
            .ok_or_else(|| CommandError::new("password_required", "password diperlukan"))?,
        AuthMethod::Key => {
            return Err(CommandError::new(
                "unsupported",
                "autentikasi kunci menunggu modul keychain (M2)",
            ));
        }
        AuthMethod::Agent => {
            return Err(CommandError::new(
                "unsupported",
                "SSH agent menunggu modul platform Windows (M2)",
            ));
        }
        AuthMethod::KeyboardInteractive => {
            return Err(CommandError::new(
                "unsupported",
                "keyboard-interactive menunggu M2",
            ));
        }
    };

    let verifier = Arc::new(StoreKnownHosts {
        pool: db.pool().clone(),
    });
    let engine = Engine::new(
        verifier,
        EngineConfig {
            unknown_host_policy: UnknownHostPolicy::Reject,
            ..EngineConfig::default()
        },
    );

    let request = ConnectRequest {
        hops: vec![Hop {
            endpoint: Endpoint {
                hostname: host.hostname.clone(),
                port: host.port,
                username,
            },
            auth: AuthMaterial::Password(Zeroizing::new(secret)),
        }],
        terminal: TerminalSize {
            cols: u32::from(cols),
            rows: u32::from(rows),
        },
    };

    let connection: Connection = engine.connect(request).await?;
    let session = connection.open_shell(None).await?;
    Ok((session, connection))
}

#[tauri::command]
pub async fn session_write(
    sessions: State<'_, Arc<Sessions>>,
    id: String,
    data: Vec<u8>,
) -> CmdResult<()> {
    sessions
        .write(&id, data)
        .map_err(|error| CommandError::new("session", error))
}

#[tauri::command]
pub async fn session_resize(
    sessions: State<'_, Arc<Sessions>>,
    id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<()> {
    sessions
        .resize(&id, cols, rows)
        .map_err(|error| CommandError::new("session", error))
}

#[tauri::command]
pub async fn session_close(sessions: State<'_, Arc<Sessions>>, id: String) -> CmdResult<()> {
    sessions.close(&id);
    Ok(())
}

/// Acknowledges that the webview consumed the last chunk. Without this signal the
/// pump holds the next one, which is how backpressure reaches the SSH window.
#[tauri::command]
pub async fn session_ack(sessions: State<'_, Arc<Sessions>>, id: String) -> CmdResult<()> {
    sessions.ack(&id);
    Ok(())
}

#[tauri::command]
pub async fn hostkey_trust(
    state: State<'_, AppState>,
    host: String,
    port: u16,
    key_type: String,
    sha256: String,
    public_key: String,
) -> CmdResult<()> {
    if !sha256.starts_with("SHA256:") {
        return Err(bad_input("fingerprint tidak valid"));
    }
    KnownHostRepo::new(state.db.pool())
        .accept(&host, port, &key_type, &public_key, &sha256)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lintas_core::Host;
    use lintas_store::Database;
    use lintas_store::repo::hosts::HostRepo;

    use super::*;

    /// `(Session, Connection)` has no Debug impl on purpose, so unwrap_err cannot
    /// be used here.
    async fn expect_error(
        result: CmdResult<(lintas_ssh::Session, Connection)>,
    ) -> CommandError {
        match result {
            Ok(_) => panic!("expected the connection to fail"),
            Err(error) => error,
        }
    }

    fn env_u16(name: &str) -> Option<u16> {
        std::env::var(name).ok().and_then(|value| value.parse().ok())
    }

    /// The full path the UI takes: host row in SQLite, password auth, host key
    /// gate, shell session, keystrokes in, terminal output out.
    #[tokio::test]
    async fn a_password_session_works_against_a_real_openssh_server() {
        let Some(port) = env_u16("LINTAS_TEST_SSH_PASSWORD_PORT") else {
            eprintln!("skipping: LINTAS_TEST_SSH_PASSWORD_PORT is not set");
            return;
        };
        let user = std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into());
        let password =
            std::env::var("LINTAS_TEST_SSH_PASSWORD").unwrap_or_else(|_| "lintas-test-pw".into());

        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let mut host = Host::new("fixture", "127.0.0.1");
        host.port = port;
        host.username = Some(user);
        host.auth_method = AuthMethod::Password;
        repo.upsert(&host).await.unwrap();

        // First attempt: the key is unknown, so the connection must abort and hand
        // back the fingerprint.
        let error =
            expect_error(connect_ssh(&db, host.id, 100, 30, Some(password.clone())).await).await;
        assert_eq!(error.code, "host_key_unknown");
        let presented = error.presented.expect("fingerprint must be reported");
        assert_eq!(presented.key_type, "ssh-ed25519");
        assert!(presented.sha256.starts_with("SHA256:"));
        assert!(!presented.public_key.is_empty(), "public key must be captured");

        // Trusting it is exactly what the dialog does.
        KnownHostRepo::new(db.pool())
            .accept("127.0.0.1", port, &presented.key_type, &presented.public_key, &presented.sha256)
            .await
            .unwrap();

        let (mut session, _connection) = connect_ssh(&db, host.id, 100, 30, Some(password))
            .await
            .expect("second attempt should connect");

        session
            .write(b"printf 'ssh-marker-%s\\n' 7\r")
            .await
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut collected = String::new();
        while Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), session.recv()).await {
                Ok(Some(chunk)) => {
                    collected.push_str(&String::from_utf8_lossy(&chunk));
                    if collected.contains("ssh-marker-7") {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        assert!(
            collected.contains("ssh-marker-7"),
            "shell never echoed the marker: {collected:?}"
        );

        session.close().await;
    }

    #[tokio::test]
    async fn a_password_host_without_a_password_is_refused_before_connecting() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let mut host = Host::new("no-secret", "127.0.0.1");
        host.port = 1; // would fail with a network error if we tried to connect
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Password;
        repo.upsert(&host).await.unwrap();

        let error = expect_error(connect_ssh(&db, host.id, 80, 24, None).await).await;
        assert_eq!(error.code, "password_required");
    }

    #[tokio::test]
    async fn key_authentication_reports_its_milestone_instead_of_hanging() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let mut host = Host::new("key-host", "127.0.0.1");
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Agent;
        repo.upsert(&host).await.unwrap();

        let error = expect_error(connect_ssh(&db, host.id, 80, 24, None).await).await;
        assert_eq!(error.code, "unsupported");
    }
}
