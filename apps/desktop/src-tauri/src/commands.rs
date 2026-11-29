use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use lintas_core::{AuthMethod, GroupId, Host, HostId, KeyId};
use lintas_pty::{LocalSession, PtySize, ShellKind, detect_shells};
use lintas_sftp::{FileEntry, RemoteFs, SftpError};
use lintas_ssh::{
    AuthMaterial, ConnectRequest, Connection, Endpoint, Engine, EngineConfig, Hop,
    HostKeyFingerprint, KnownHostVerdict, KnownHostVerifier, SshError, TerminalSize,
    UnknownHostPolicy,
};
use lintas_store::HostFilter;
use lintas_store::repo::groups::{GroupDefaults, GroupRepo};
use lintas_store::repo::hosts::HostRepo;
use lintas_store::repo::keys::{KeyRepo, NewKey};
use lintas_store::repo::known_hosts::KnownHostRepo;
use lintas_store::repo::vault_keys::VaultKeyRepo;
use lintas_vault::{FieldAad, KdfParams, Vault};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

use crate::keychain;
use crate::sessions::{Sessions, spawn_pty, spawn_ssh};
use crate::sftp_hub::SftpHub;
use crate::state::AppState;
use crate::tunnels::{TunnelDto, Tunnels};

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
    pub presented: Option<Box<HostKeyDto>>,
    /// Set when the failure belongs to a jump hop rather than the target. The
    /// dialog trusts the key against this address, not the target's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hop: Option<Box<HopRefDto>>,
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

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HopRefDto {
    pub id: String,
    pub label: String,
    pub hostname: String,
    pub port: u16,
}

impl From<&Host> for HopRefDto {
    fn from(host: &Host) -> Self {
        Self {
            id: host.id.to_string(),
            label: host.label.clone(),
            hostname: host.hostname.clone(),
            port: host.port,
        }
    }
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            presented: None,
            hop: None,
        }
    }

    /// A failure that belongs to one hop of the chain. The UI uses `hop` to
    /// name the right server in the prompt.
    fn at_hop(code: &str, message: impl Into<String>, hop: &Host) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            presented: None,
            hop: Some(Box::new(HopRefDto::from(hop))),
        }
    }
}

impl From<SshError> for CommandError {
    fn from(error: SshError) -> Self {
        match error {
            SshError::HostKeyUnknown { presented, .. } => Self {
                code: "host_key_unknown".into(),
                message: "host key belum dikenal".into(),
                presented: Some(Box::new(HostKeyDto::from(presented.as_ref()))),
                hop: None,
            },
            SshError::HostKeyChanged {
                presented, stored, ..
            } => Self {
                code: "host_key_changed".into(),
                message: format!("host key berubah, tersimpan {}", stored.sha256),
                presented: Some(Box::new(HostKeyDto::from(presented.as_ref()))),
                hop: None,
            },
            SshError::AuthFailed => Self::new("auth_failed", "autentikasi ditolak server"),
            // The engine's messages already say what is missing and what to do
            // about it; prefixing them made "agent is not running" read as a
            // missing feature.
            SshError::Unsupported(what) => Self::new("unsupported", what.to_string()),
            other => Self::new("ssh", other.to_string()),
        }
    }
}

impl From<SftpError> for CommandError {
    fn from(error: SftpError) -> Self {
        let code = match &error {
            SftpError::NotFound(_) => "not_found",
            SftpError::Denied(_) => "denied",
            SftpError::PathEscape => "path_escape",
            SftpError::Unsupported(_) => "unsupported",
            SftpError::SessionClosed => "session",
            _ => "sftp",
        };
        Self::new(code, error.to_string())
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
    pub key_id: Option<String>,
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
            key_id: host.key_id.map(|id| id.to_string()),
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
    pub key_id: Option<String>,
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
    let created =
        tokio::task::spawn_blocking(move || Vault::create(&password, KdfParams::default()))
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
pub async fn group_create(state: State<'_, AppState>, input: GroupInputDto) -> CmdResult<GroupDto> {
    state.with_vault(|_| ())?;
    let repo = GroupRepo::new(state.db.pool());
    let group = repo
        .create(
            None,
            &input.name,
            &input.code,
            &input.color,
            &GroupDefaults::default(),
        )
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
pub async fn hosts_list(
    state: State<'_, AppState>,
    query: Option<String>,
) -> CmdResult<Vec<HostDto>> {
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

    // Toggling auth to password and back must not silently drop the key the user
    // already chose, so an omitted key keeps the previous one.
    host.key_id = match input.key_id.as_deref().filter(|raw| !raw.is_empty()) {
        Some(raw) => {
            let key_id = KeyId::parse(raw).map_err(|_| bad_input("id kunci tidak valid"))?;
            KeyRepo::new(state.db.pool())
                .get(key_id)
                .await
                .map_err(|_| bad_input("kunci tidak ditemukan di keychain"))?;
            Some(key_id)
        }
        None => host.key_id,
    };
    if host.auth_method == AuthMethod::Key && host.key_id.is_none() {
        return Err(bad_input("pilih kunci dari keychain untuk metode ini"));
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyDto {
    pub id: String,
    pub label: String,
    pub algorithm: String,
    pub public_key: String,
    pub fingerprint: String,
    /// True when the file arrived passphrase-protected. The stored body itself
    /// is always unencrypted, because the vault is the lock.
    pub has_passphrase: bool,
    pub created_at: i64,
}

impl From<&lintas_store::StoredKey> for KeyDto {
    fn from(key: &lintas_store::StoredKey) -> Self {
        Self {
            id: key.id.to_string(),
            label: key.label.clone(),
            algorithm: key.algorithm.clone(),
            public_key: key.public_key.clone(),
            fingerprint: key.fingerprint_sha256.clone(),
            has_passphrase: key.has_passphrase,
            created_at: key.created_at,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyGenerateInput {
    pub label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyImportInput {
    pub label: String,
    pub private_key: String,
    #[serde(default)]
    pub passphrase: Option<String>,
}

fn keychain_error(error: keychain::KeychainError) -> CommandError {
    use keychain::KeychainError;
    let code = match error {
        KeychainError::Empty => "bad_input",
        KeychainError::TooLarge => "bad_input",
        KeychainError::Malformed => "bad_key",
        KeychainError::PassphraseRequired => "passphrase_required",
        KeychainError::WrongPassphrase => "bad_passphrase",
        KeychainError::Generate => "key_generate",
    };
    CommandError::new(code, error.to_string())
}

/// Seals a field and stores a key row. Shared by generate and import so the two
/// paths cannot drift on AAD or on which columns get sealed.
async fn persist_key(
    state: &AppState,
    label: &str,
    parsed: keychain::ParsedKey,
) -> CmdResult<KeyDto> {
    let label = label.trim().to_string();
    if label.is_empty() {
        return Err(bad_input("label kunci wajib diisi"));
    }
    let id = KeyId::new();
    let row = id.to_string();

    let private_key_enc = state.with_vault(|vault| {
        vault.seal_field(
            &FieldAad::new("ssh_keys", "private_key_enc", &row),
            parsed.private_key.as_bytes(),
        )
    })??;
    let passphrase_enc = match parsed.passphrase.as_deref() {
        Some(passphrase) => Some(state.with_vault(|vault| {
            vault.seal_field(
                &FieldAad::new("ssh_keys", "passphrase_enc", &row),
                passphrase.as_bytes(),
            )
        })??),
        None => None,
    };

    let repo = KeyRepo::new(state.db.pool());
    repo.insert(&NewKey {
        id,
        label: &label,
        algorithm: &parsed.algorithm,
        public_key: &parsed.public_key,
        fingerprint_sha256: &parsed.fingerprint_sha256,
        private_key_enc: &private_key_enc,
        passphrase_enc: passphrase_enc.as_deref(),
    })
    .await?;

    Ok(KeyDto::from(&repo.get(id).await?))
}

#[tauri::command]
pub async fn keys_list(state: State<'_, AppState>) -> CmdResult<Vec<KeyDto>> {
    state.with_vault(|_| ())?;
    Ok(KeyRepo::new(state.db.pool())
        .list()
        .await?
        .iter()
        .map(KeyDto::from)
        .collect())
}

#[tauri::command]
pub async fn key_generate(
    state: State<'_, AppState>,
    input: KeyGenerateInput,
) -> CmdResult<KeyDto> {
    state.with_vault(|_| ())?;
    let parsed = keychain::generate_ed25519().map_err(keychain_error)?;
    persist_key(&state, &input.label, parsed).await
}

#[tauri::command]
pub async fn key_import(state: State<'_, AppState>, input: KeyImportInput) -> CmdResult<KeyDto> {
    state.with_vault(|_| ())?;
    // Parsing runs Argon2 only for passphrase-protected keys, which is slow
    // enough to matter, and both key parsing and KDF work block.
    let parsed = tokio::task::spawn_blocking(move || {
        keychain::parse(&input.private_key, input.passphrase.as_deref())
    })
    .await
    .map_err(|_| CommandError::new("key_import", "impor kunci gagal"))?
    .map_err(keychain_error)?;
    persist_key(&state, &input.label, parsed).await
}

#[tauri::command]
pub async fn key_delete(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.with_vault(|_| ())?;
    let id = KeyId::parse(&id).map_err(|_| bad_input("id kunci tidak valid"))?;
    KeyRepo::new(state.db.pool())
        .soft_delete(id)
        .await
        .map_err(|error| match error {
            lintas_store::StoreError::Invalid(_) => {
                CommandError::new("key_in_use", "kunci masih dipakai host")
            }
            other => other.into(),
        })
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
            .accept(
                host,
                port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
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
    tunnels: State<'_, Arc<Tunnels>>,
    sftp: State<'_, Arc<SftpHub>>,
    host_id: String,
    cols: u16,
    rows: u16,
    password: Option<String>,
    hop_passwords: Option<HashMap<String, String>>,
    on_data: Channel<InvokeResponseBody>,
) -> CmdResult<String> {
    // A locked vault must not be able to start a session: the whole point of the
    // lock is that credentials are gone from memory.
    state.with_vault(|_| ())?;

    let id = HostId::parse(&host_id).map_err(|_| bad_input("id host tidak valid"))?;
    let (session, connection) = connect_ssh(
        &state,
        id,
        cols,
        rows,
        password,
        &hop_passwords.unwrap_or_default(),
    )
    .await?;

    Ok(spawn_ssh(
        app,
        Arc::clone(sessions.inner()),
        Arc::clone(tunnels.inner()),
        Arc::clone(sftp.inner()),
        session,
        connection,
        on_data,
    ))
}

/// The connection path the command uses, without any Tauri types, so it can be
/// tested against a real sshd.
///
/// `hop_passwords` is keyed by host id. A jump hop that needs a password and has
/// none fails with `hop_password_required` before any socket is opened, which is
/// what lets the UI ask once per hop instead of failing after three connections.
pub(crate) async fn connect_ssh(
    state: &AppState,
    id: HostId,
    cols: u16,
    rows: u16,
    password: Option<String>,
    hop_passwords: &HashMap<String, String>,
) -> CmdResult<(lintas_ssh::Session, Connection)> {
    state.with_vault(|_| ())?;
    let host = HostRepo::new(state.db.pool()).get(id).await?;

    let mut chain = Vec::with_capacity(host.jump_hosts.len() + 1);
    for jump_id in &host.jump_hosts {
        let jump =
            HostRepo::new(state.db.pool())
                .get(*jump_id)
                .await
                .map_err(|error| match error {
                    lintas_store::StoreError::NotFound => CommandError::new(
                        "jump_missing",
                        "jump host yang tersimpan sudah tidak ada",
                    ),
                    other => other.into(),
                })?;
        if !jump.jump_hosts.is_empty() {
            return Err(CommandError::at_hop(
                "jump_nested_unsupported",
                format!(
                    "{} punya jump host sendiri; rantai bersarang belum didukung",
                    jump.label
                ),
                &jump,
            ));
        }
        chain.push(jump);
    }
    chain.push(host);

    let mut hops = Vec::with_capacity(chain.len());
    for (index, node) in chain.iter().enumerate() {
        let is_target = index + 1 == chain.len();
        let username = node
            .username
            .clone()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                let message = format!("{} belum punya username", node.label);
                if is_target {
                    CommandError::new("username_required", message)
                } else {
                    CommandError::at_hop("username_required", message, node)
                }
            })?;

        hops.push(Hop {
            endpoint: Endpoint {
                hostname: node.hostname.clone(),
                port: node.port,
                username,
            },
            auth: auth_for(state, node, is_target, password.clone(), hop_passwords).await?,
        });
    }

    let verifier = Arc::new(StoreKnownHosts {
        pool: state.db.pool().clone(),
    });
    let engine = Engine::new(
        verifier,
        EngineConfig {
            unknown_host_policy: UnknownHostPolicy::Reject,
            ..EngineConfig::default()
        },
    );

    let request = ConnectRequest {
        hops,
        terminal: TerminalSize {
            cols: u32::from(cols),
            rows: u32::from(rows),
        },
    };

    let connection = match engine.connect(request).await {
        Ok(connection) => connection,
        Err(error) => return Err(annotate_hop(error, &chain)),
    };
    let session = connection.open_shell(None).await?;
    Ok((session, connection))
}

/// Resolves one node's credential. The target may use the password the user just
/// typed; hops may only use a password already collected for that hop, or a key
/// from the keychain. Guessing is what produces three failed logins in a row.
async fn auth_for(
    state: &AppState,
    node: &Host,
    is_target: bool,
    target_password: Option<String>,
    hop_passwords: &HashMap<String, String>,
) -> CmdResult<AuthMaterial> {
    match node.auth_method {
        AuthMethod::Password | AuthMethod::Prompt => {
            let candidate = if is_target {
                target_password
            } else {
                hop_passwords.get(&node.id.to_string()).cloned()
            };
            let password = candidate.filter(|value| !value.is_empty()).ok_or_else(|| {
                if is_target {
                    CommandError::new("password_required", "password diperlukan")
                } else {
                    CommandError::at_hop(
                        "hop_password_required",
                        format!("{} butuh password", node.label),
                        node,
                    )
                }
            })?;
            Ok(AuthMaterial::Password(Zeroizing::new(password)))
        }
        AuthMethod::Key => {
            let key_id = node.key_id.ok_or_else(|| {
                let message = format!("{} memakai kunci tapi belum memilihnya", node.label);
                if is_target {
                    CommandError::new("key_required", message)
                } else {
                    CommandError::at_hop("key_required", message, node)
                }
            })?;
            let blob = KeyRepo::new(state.db.pool())
                .private_key_enc(key_id)
                .await
                .map_err(|error| match error {
                    lintas_store::StoreError::NotFound => CommandError::new(
                        "key_required",
                        "kunci host ini sudah tidak ada di keychain",
                    ),
                    other => other.into(),
                })?;
            let row = key_id.to_string();
            let aad = FieldAad::new("ssh_keys", "private_key_enc", &row);
            let plaintext = state.with_vault(|vault| vault.open_field(&aad, &blob))??;
            let text = String::from_utf8(plaintext.to_vec())
                .map_err(|_| CommandError::new("bad_key", "kunci tersimpan rusak"))?;
            Ok(AuthMaterial::Key {
                private_key: Zeroizing::new(text),
            })
        }
        AuthMethod::Agent => Err(if is_target {
            CommandError::new(
                "unsupported",
                "SSH agent menunggu modul platform Windows (M2)",
            )
        } else {
            CommandError::at_hop(
                "unsupported",
                format!("{} memakai agent, belum didukung", node.label),
                node,
            )
        }),
        AuthMethod::KeyboardInteractive => Err(if is_target {
            CommandError::new("unsupported", "keyboard-interactive menunggu M2")
        } else {
            CommandError::at_hop(
                "unsupported",
                format!(
                    "{} memakai keyboard-interactive, belum didukung",
                    node.label
                ),
                node,
            )
        }),
    }
}

/// Names the hop that refused its host key. Without this the dialog would offer
/// to trust the target's address for the bastion's key.
fn annotate_hop(error: SshError, chain: &[Host]) -> CommandError {
    let address = match &error {
        SshError::HostKeyUnknown { address, .. } | SshError::HostKeyChanged { address, .. } => {
            Some(address.as_ref().clone())
        }
        _ => None,
    };
    let mut mapped = CommandError::from(error);
    if let Some(address) = address
        && let Some(node) = chain
            .iter()
            .find(|node| node.hostname == address.hostname && node.port == address.port)
    {
        mapped.hop = Some(Box::new(HopRefDto::from(node)));
    }
    mapped
}

/// Starts a local forward on the session that is already open. The listener is
/// loopback only; see `Tunnels::check_bind`.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn tunnel_start(
    sessions: State<'_, Arc<Sessions>>,
    tunnels: State<'_, Arc<Tunnels>>,
    session_id: String,
    kind: Option<String>,
    target_host: Option<String>,
    target_port: Option<u16>,
    bind_host: Option<String>,
    bind_port: Option<u16>,
) -> CmdResult<TunnelDto> {
    let opener = sessions
        .opener(&session_id)
        .ok_or_else(|| CommandError::new("session", "sesi tidak dikenal atau sudah berakhir"))?;
    tunnels
        .start(
            &session_id,
            opener,
            kind.as_deref().unwrap_or("local"),
            bind_host.as_deref().unwrap_or("127.0.0.1"),
            bind_port.unwrap_or(0),
            target_host.as_deref(),
            target_port,
        )
        .await
}

#[tauri::command]
pub async fn tunnel_stop(tunnels: State<'_, Arc<Tunnels>>, id: String) -> CmdResult<()> {
    tunnels.stop(&id)
}

#[tauri::command]
pub async fn tunnel_list(tunnels: State<'_, Arc<Tunnels>>) -> CmdResult<Vec<TunnelDto>> {
    Ok(tunnels.list())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntryDto {
    pub name: String,
    pub path: String,
    pub kind: lintas_sftp::EntryKind,
    pub size: u64,
    pub mode: Option<u32>,
    pub modified_at: Option<i64>,
}

impl From<&FileEntry> for FileEntryDto {
    fn from(entry: &FileEntry) -> Self {
        Self {
            name: entry.name.clone(),
            path: entry.path.clone(),
            kind: entry.kind,
            size: entry.size,
            mode: entry.mode,
            modified_at: entry.modified_at,
        }
    }
}

/// Runs one SFTP operation on the session's cached client. A dead channel
/// evicts the client so the next call reopens; a missing file does not.
async fn with_sftp<T, F>(
    hub: &SftpHub,
    sessions: &Sessions,
    session_id: &str,
    op: F,
) -> CmdResult<T>
where
    F: AsyncFnOnce(&RemoteFs) -> Result<T, SftpError>,
{
    let opener = sessions
        .opener(session_id)
        .ok_or_else(|| CommandError::new("session", "sesi tidak dikenal atau sudah berakhir"))?;
    let client = hub.get(session_id, opener).await?;
    let guard = client.lock().await;
    let result = op(&guard).await;
    drop(guard);
    if let Err(error) = &result {
        hub.evict(session_id, error).await;
    }
    Ok(result?)
}

#[tauri::command]
pub async fn sftp_list(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    path: String,
) -> CmdResult<Vec<FileEntryDto>> {
    let entries = with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.list(&path).await
    })
    .await?;
    Ok(entries.iter().map(FileEntryDto::from).collect())
}

/// `None` means the path does not exist, which the upload flow needs before it
/// overwrites anything.
#[tauri::command]
pub async fn sftp_stat(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    path: String,
) -> CmdResult<Option<FileEntryDto>> {
    let outcome = with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.stat(&path).await
    })
    .await;
    match outcome {
        Ok(entry) => Ok(Some(FileEntryDto::from(&entry))),
        Err(error) if error.code == "not_found" => Ok(None),
        Err(error) => Err(error),
    }
}

#[tauri::command]
pub async fn sftp_mkdir(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    path: String,
) -> CmdResult<()> {
    with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.mkdir(&path).await
    })
    .await
}

#[tauri::command]
pub async fn sftp_rename(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    from: String,
    to: String,
) -> CmdResult<()> {
    with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.rename(&from, &to).await
    })
    .await
}

#[tauri::command]
pub async fn sftp_remove(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    path: String,
    directory: bool,
) -> CmdResult<()> {
    with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.remove(&path, directory).await
    })
    .await
}

/// Progress arrives as byte counts on a channel, not as events, so a slow
/// transfer cannot outrun a slow renderer without the channel applying
/// backpressure.
#[tauri::command]
pub async fn sftp_download(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    remote_path: String,
    local_path: String,
    on_progress: Channel<u64>,
) -> CmdResult<u64> {
    let local = local_destination(&local_path)?;
    with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.download(&remote_path, &local, &mut |bytes| {
            let _ = on_progress.send(bytes);
        })
        .await
    })
    .await
}

#[tauri::command]
pub async fn sftp_upload(
    sessions: State<'_, Arc<Sessions>>,
    hub: State<'_, Arc<SftpHub>>,
    session_id: String,
    local_path: String,
    remote_path: String,
    on_progress: Channel<u64>,
) -> CmdResult<u64> {
    let local = local_destination(&local_path)?;
    with_sftp(&hub, &sessions, &session_id, async |fs| {
        fs.upload(&local, &remote_path, &mut |bytes| {
            let _ = on_progress.send(bytes);
        })
        .await
    })
    .await
}

/// Local paths come from the native file dialog. They are still checked: an
/// absolute path with no NUL is the only shape that can be a real file, and a
/// relative one would resolve against whatever the app's cwd happens to be.
fn local_destination(path: &str) -> CmdResult<std::path::PathBuf> {
    if path.contains('\0') || path.trim().is_empty() {
        return Err(bad_input("path lokal tidak valid"));
    }
    let path = std::path::Path::new(path);
    if !path.is_absolute() {
        return Err(bad_input("path lokal harus absolut"));
    }
    Ok(path.to_path_buf())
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
pub async fn session_close(
    sessions: State<'_, Arc<Sessions>>,
    tunnels: State<'_, Arc<Tunnels>>,
    sftp: State<'_, Arc<SftpHub>>,
    id: String,
) -> CmdResult<()> {
    tunnels.stop_session(&id);
    sftp.forget(&id).await;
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
    async fn expect_error(result: CmdResult<(lintas_ssh::Session, Connection)>) -> CommandError {
        match result {
            Ok(_) => panic!("expected the connection to fail"),
            Err(error) => error,
        }
    }

    fn env_u16(name: &str) -> Option<u16> {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
    }

    /// A vault is part of the connect path now, not just the IPC wrapper: key
    /// material is sealed at rest, so a locked state must not connect.
    fn unlocked(db: Database) -> AppState {
        let state = AppState::new(db, std::path::PathBuf::from("/tmp/opencode/lintas-test"));
        let (vault, _material, _recovery) =
            Vault::create("test-pw", KdfParams::fast_for_tests()).unwrap();
        state.set_vault(Some(vault));
        state
    }

    async fn read_marker(session: &mut lintas_ssh::Session, marker: &str) -> String {
        session
            .write(format!("printf '{marker}-%s\\n' 7\r").as_bytes())
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut collected = String::new();
        while Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), session.recv()).await {
                Ok(Some(chunk)) => {
                    collected.push_str(&String::from_utf8_lossy(&chunk));
                    if collected.contains(&format!("{marker}-7")) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        collected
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

        let state = unlocked(Database::in_memory().await.unwrap());
        let repo = HostRepo::new(state.db.pool());
        let mut host = Host::new("fixture", "127.0.0.1");
        host.port = port;
        host.username = Some(user);
        host.auth_method = AuthMethod::Password;
        repo.upsert(&host).await.unwrap();

        // First attempt: the key is unknown, so the connection must abort and hand
        // back the fingerprint.
        let error = expect_error(
            connect_ssh(
                &state,
                host.id,
                100,
                30,
                Some(password.clone()),
                &HashMap::new(),
            )
            .await,
        )
        .await;
        assert_eq!(error.code, "host_key_unknown");
        let presented = error.presented.expect("fingerprint must be reported");
        assert_eq!(presented.key_type, "ssh-ed25519");
        assert!(presented.sha256.starts_with("SHA256:"));
        assert!(
            !presented.public_key.is_empty(),
            "public key must be captured"
        );

        // Trusting it is exactly what the dialog does.
        KnownHostRepo::new(state.db.pool())
            .accept(
                "127.0.0.1",
                port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        let (mut session, _connection) =
            connect_ssh(&state, host.id, 100, 30, Some(password), &HashMap::new())
                .await
                .expect("second attempt should connect");

        let collected = read_marker(&mut session, "ssh-marker").await;
        assert!(
            collected.contains("ssh-marker-7"),
            "shell never echoed the marker: {collected:?}"
        );

        session.close().await;
    }

    /// Import, seal, store, then authenticate with the stored key. This is the
    /// keychain path end to end against a server that refuses passwords.
    #[tokio::test]
    async fn an_imported_key_authenticates_against_a_key_only_server() {
        let Ok(path) = std::env::var("LINTAS_TEST_SSH_KEY") else {
            eprintln!("skipping: LINTAS_TEST_SSH_KEY is not set");
            return;
        };
        let Some(port) = env_u16("LINTAS_TEST_SSH_PORT") else {
            eprintln!("skipping: LINTAS_TEST_SSH_PORT is not set");
            return;
        };
        let user = std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into());

        let state = unlocked(Database::in_memory().await.unwrap());
        let body = std::fs::read_to_string(&path).unwrap();
        let parsed = keychain::parse(&body, None).unwrap();
        let imported = persist_key(&state, "fixture", parsed).await.unwrap();

        let key_id = KeyId::parse(&imported.id).unwrap();
        let mut host = Host::new("key-fixture", "127.0.0.1");
        host.port = port;
        host.username = Some(user);
        host.auth_method = AuthMethod::Key;
        host.key_id = Some(key_id);
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        let error =
            expect_error(connect_ssh(&state, host.id, 100, 30, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "host_key_unknown");
        let presented = error.presented.expect("fingerprint must be reported");
        KnownHostRepo::new(state.db.pool())
            .accept(
                "127.0.0.1",
                port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        let (mut session, _connection) =
            connect_ssh(&state, host.id, 100, 30, None, &HashMap::new())
                .await
                .expect("key auth should connect");
        let collected = read_marker(&mut session, "key-marker").await;
        assert!(
            collected.contains("key-marker-7"),
            "shell never echoed the marker: {collected:?}"
        );
        session.close().await;
    }

    /// Two fixture servers, one reached through the other. Each hop has its own
    /// host key check, and the error must name the hop that refused.
    #[tokio::test]
    async fn a_jump_chain_reaches_the_far_server_through_the_near_one() {
        let Ok(path) = std::env::var("LINTAS_TEST_SSH_KEY") else {
            eprintln!("skipping: LINTAS_TEST_SSH_KEY is not set");
            return;
        };
        let (Some(near_port), Some(far_port)) = (
            env_u16("LINTAS_TEST_SSH_PORT"),
            env_u16("LINTAS_TEST_SSH_JUMP_PORT"),
        ) else {
            eprintln!("skipping: LINTAS_TEST_SSH_PORT / JUMP_PORT are not set");
            return;
        };
        let user = std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into());

        let state = unlocked(Database::in_memory().await.unwrap());
        let body = std::fs::read_to_string(&path).unwrap();
        let key = persist_key(&state, "fixture", keychain::parse(&body, None).unwrap())
            .await
            .unwrap();
        let key_id = KeyId::parse(&key.id).unwrap();
        let hosts = HostRepo::new(state.db.pool());

        let mut near = Host::new("near", "127.0.0.1");
        near.port = near_port;
        near.username = Some(user.clone());
        near.auth_method = AuthMethod::Key;
        near.key_id = Some(key_id);
        hosts.upsert(&near).await.unwrap();

        let mut far = Host::new("far", "127.0.0.1");
        far.port = far_port;
        far.username = Some(user);
        far.auth_method = AuthMethod::Key;
        far.key_id = Some(key_id);
        far.jump_hosts = vec![near.id];
        hosts.upsert(&far).await.unwrap();

        // The near hop's key is unknown first, and the error must point at it.
        let error =
            expect_error(connect_ssh(&state, far.id, 100, 30, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "host_key_unknown");
        let hop = error.hop.expect("the refusing hop must be named");
        assert_eq!(hop.id, near.id.to_string());
        assert_eq!(hop.port, near_port);
        let presented = error.presented.unwrap();
        KnownHostRepo::new(state.db.pool())
            .accept(
                &hop.hostname,
                hop.port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        // Then the far hop's key, which is a different known_hosts row.
        let error =
            expect_error(connect_ssh(&state, far.id, 100, 30, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "host_key_unknown");
        let hop = error.hop.expect("the refusing hop must be named");
        assert_eq!(hop.id, far.id.to_string());
        assert_eq!(hop.port, far_port);
        let presented = error.presented.unwrap();
        KnownHostRepo::new(state.db.pool())
            .accept(
                &hop.hostname,
                hop.port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        let (mut session, _connection) =
            connect_ssh(&state, far.id, 100, 30, None, &HashMap::new())
                .await
                .expect("the chain should connect once both keys are trusted");
        let collected = read_marker(&mut session, "jump-marker").await;
        assert!(
            collected.contains("jump-marker-7"),
            "shell never echoed the marker: {collected:?}"
        );
        session.close().await;
    }

    #[tokio::test]
    async fn a_jump_hop_that_needs_a_password_asks_for_that_hop() {
        let state = unlocked(Database::in_memory().await.unwrap());
        let hosts = HostRepo::new(state.db.pool());

        let mut bastion = Host::new("bastion", "10.0.0.1");
        bastion.username = Some("ops".into());
        bastion.auth_method = AuthMethod::Password;
        hosts.upsert(&bastion).await.unwrap();

        let mut target = Host::new("web", "10.0.0.5");
        target.username = Some("deploy".into());
        target.auth_method = AuthMethod::Key;
        target.key_id = Some({
            let dto = persist_key(&state, "k", keychain::generate_ed25519().unwrap())
                .await
                .unwrap();
            KeyId::parse(&dto.id).unwrap()
        });
        target.jump_hosts = vec![bastion.id];
        hosts.upsert(&target).await.unwrap();

        let error =
            expect_error(connect_ssh(&state, target.id, 80, 24, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "hop_password_required");
        assert_eq!(error.hop.expect("hop must be named").label, "bastion");
    }

    /// A real SFTP subsystem on a real sshd: mkdir, upload, list, stat, rename,
    /// download, remove, rmdir. The download is compared byte for byte.
    #[tokio::test]
    async fn sftp_round_trips_a_file_against_a_real_server() {
        let Ok(path) = std::env::var("LINTAS_TEST_SSH_KEY") else {
            eprintln!("skipping: LINTAS_TEST_SSH_KEY is not set");
            return;
        };
        let Some(port) = env_u16("LINTAS_TEST_SSH_PORT") else {
            eprintln!("skipping: LINTAS_TEST_SSH_PORT is not set");
            return;
        };
        let user = std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into());

        let state = unlocked(Database::in_memory().await.unwrap());
        let body = std::fs::read_to_string(&path).unwrap();
        let key = persist_key(&state, "fixture", keychain::parse(&body, None).unwrap())
            .await
            .unwrap();
        let key_id = KeyId::parse(&key.id).unwrap();

        let mut host = Host::new("sftp-fixture", "127.0.0.1");
        host.port = port;
        host.username = Some(user);
        host.auth_method = AuthMethod::Key;
        host.key_id = Some(key_id);
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        // Trust the host key, then take the connection before the shell does.
        let error =
            expect_error(connect_ssh(&state, host.id, 100, 30, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "host_key_unknown");
        let presented = error.presented.unwrap();
        KnownHostRepo::new(state.db.pool())
            .accept(
                "127.0.0.1",
                port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        let (session, connection) = connect_ssh(&state, host.id, 100, 30, None, &HashMap::new())
            .await
            .expect("key auth should connect");
        session.close().await;
        let (opener, driver) = lintas_ssh::split_connection(connection);
        let driver = tokio::spawn(driver);

        let fs = RemoteFs::open(opener.open_subsystem("sftp").await.unwrap())
            .await
            .expect("sftp subsystem should start");

        let remote_dir = format!("/tmp/lintas-sftp-{}", uuid::Uuid::now_v7());
        fs.mkdir(&remote_dir).await.expect("mkdir");

        let payload = b"lintas sftp round trip\n".repeat(512);
        fs.write(&format!("{remote_dir}/hello.txt"), &payload)
            .await
            .expect("write");

        let entries = fs.list(&remote_dir).await.unwrap();
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["hello.txt"]);
        assert_eq!(entries[0].size, payload.len() as u64);
        assert!(matches!(entries[0].kind, lintas_sftp::EntryKind::File));

        fs.rename(
            &format!("{remote_dir}/hello.txt"),
            &format!("{remote_dir}/renamed.txt"),
        )
        .await
        .expect("rename");
        let stat = fs.stat(&format!("{remote_dir}/renamed.txt")).await.unwrap();
        assert_eq!(stat.size, payload.len() as u64);

        let local_dir = std::env::temp_dir().join(format!("lintas-sftp-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&local_dir).unwrap();
        let local_file = local_dir.join("renamed.txt");
        let mut reported = 0u64;
        let written = fs
            .download(
                &format!("{remote_dir}/renamed.txt"),
                &local_file,
                &mut |bytes| {
                    reported = bytes;
                },
            )
            .await
            .expect("download");
        assert_eq!(written, payload.len() as u64);
        assert_eq!(reported, payload.len() as u64);
        assert_eq!(std::fs::read(&local_file).unwrap(), payload);

        let local_copy = local_dir.join("copy.txt");
        std::fs::write(&local_copy, b"from the client").unwrap();
        fs.upload(&local_copy, &format!("{remote_dir}/copy.txt"), &mut |_| {})
            .await
            .expect("upload");
        assert_eq!(
            fs.read(&format!("{remote_dir}/copy.txt"), 1024)
                .await
                .unwrap(),
            b"from the client"
        );

        fs.remove(&format!("{remote_dir}/renamed.txt"), false)
            .await
            .expect("remove file");
        fs.remove(&format!("{remote_dir}/copy.txt"), false)
            .await
            .expect("remove file");
        fs.remove(&remote_dir, true).await.expect("rmdir");
        assert!(matches!(
            fs.stat(&remote_dir).await,
            Err(SftpError::NotFound(_))
        ));

        fs.close().await;
        let _ = std::fs::remove_dir_all(&local_dir);
        driver.abort();
    }

    /// The cache exists to skip the handshake on every click, so the test asserts
    /// identity of the client, not just that a listing works.
    #[tokio::test]
    async fn the_sftp_client_is_reused_until_the_session_goes_away() {
        let Ok(path) = std::env::var("LINTAS_TEST_SSH_KEY") else {
            eprintln!("skipping: LINTAS_TEST_SSH_KEY is not set");
            return;
        };
        let Some(port) = env_u16("LINTAS_TEST_SSH_PORT") else {
            eprintln!("skipping: LINTAS_TEST_SSH_PORT is not set");
            return;
        };
        let user = std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into());

        let state = unlocked(Database::in_memory().await.unwrap());
        let body = std::fs::read_to_string(&path).unwrap();
        let key = persist_key(&state, "fixture", keychain::parse(&body, None).unwrap())
            .await
            .unwrap();
        let mut host = Host::new("hub-fixture", "127.0.0.1");
        host.port = port;
        host.username = Some(user);
        host.auth_method = AuthMethod::Key;
        host.key_id = Some(KeyId::parse(&key.id).unwrap());
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        let error =
            expect_error(connect_ssh(&state, host.id, 100, 30, None, &HashMap::new()).await).await;
        let presented = error.presented.unwrap();
        KnownHostRepo::new(state.db.pool())
            .accept(
                "127.0.0.1",
                port,
                &presented.key_type,
                &presented.public_key,
                &presented.sha256,
            )
            .await
            .unwrap();

        let (session, connection) = connect_ssh(&state, host.id, 100, 30, None, &HashMap::new())
            .await
            .expect("connect");
        session.close().await;
        let (opener, driver) = lintas_ssh::split_connection(connection);
        let driver = tokio::spawn(driver);

        let hub = SftpHub::new();
        let first = hub.get("sess-test", opener.clone()).await.unwrap();
        let second = hub.get("sess-test", opener.clone()).await.unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&first, &second),
            "the second call must reuse the client"
        );
        first.lock().await.list("/").await.expect("listing works");

        hub.forget("sess-test").await;
        let third = hub.get("sess-test", opener).await.unwrap();
        assert!(
            !std::sync::Arc::ptr_eq(&first, &third),
            "after eviction a new client must be opened"
        );

        drop(first);
        drop(second);
        drop(third);
        driver.abort();
    }

    #[tokio::test]
    async fn sftp_paths_outside_the_root_are_refused_before_the_server_sees_them() {
        let state = unlocked(Database::in_memory().await.unwrap());
        assert!(matches!(
            lintas_sftp::absolute("/.."),
            Err(SftpError::PathEscape)
        ));
        // The command surface rejects a relative local path outright.
        assert_eq!(
            local_destination("relative/file.txt").unwrap_err().code,
            "bad_input"
        );
        // `/tmp/x` is absolute on Unix and not on Windows, so the probe has to be
        // the platform's own temp directory.
        let probe = std::env::temp_dir().join("lintas-file.txt");
        assert!(local_destination(&probe.to_string_lossy()).is_ok());
        let _ = &state;
    }

    #[tokio::test]
    async fn the_sealed_key_never_appears_in_the_row() {
        let state = unlocked(Database::in_memory().await.unwrap());
        let parsed = keychain::generate_ed25519().unwrap();
        let fingerprint = parsed.fingerprint_sha256.clone();
        let dto = persist_key(&state, "generated", parsed).await.unwrap();

        let key_id = KeyId::parse(&dto.id).unwrap();
        let blob = KeyRepo::new(state.db.pool())
            .private_key_enc(key_id)
            .await
            .unwrap();
        assert!(!String::from_utf8_lossy(&blob).contains("PRIVATE KEY"));
        let aad = FieldAad::new("ssh_keys", "private_key_enc", &dto.id);
        let opened = state
            .with_vault(|vault| vault.open_field(&aad, &blob))
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&opened).contains("BEGIN OPENSSH PRIVATE KEY"));
        assert_eq!(dto.fingerprint, fingerprint);
    }

    #[tokio::test]
    async fn a_key_host_without_a_key_is_refused_by_the_repository() {
        let state = unlocked(Database::in_memory().await.unwrap());
        let mut host = Host::new("no-key", "127.0.0.1");
        host.port = 1;
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Key;

        // The domain type refuses the row, so a keyless key-host cannot reach
        // the connect path at all.
        assert!(matches!(
            HostRepo::new(state.db.pool()).upsert(&host).await,
            Err(lintas_store::StoreError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn a_password_host_without_a_password_is_refused_before_connecting() {
        let state = unlocked(Database::in_memory().await.unwrap());
        let mut host = Host::new("no-secret", "127.0.0.1");
        host.port = 1; // would fail with a network error if we tried to connect
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Password;
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        let error =
            expect_error(connect_ssh(&state, host.id, 80, 24, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "password_required");
    }

    #[tokio::test]
    async fn a_locked_vault_cannot_start_a_session() {
        let db = Database::in_memory().await.unwrap();
        let state = AppState::new(db, std::path::PathBuf::from("/tmp/opencode/lintas-test"));
        let mut host = Host::new("locked", "127.0.0.1");
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Password;
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        let error = expect_error(
            connect_ssh(&state, host.id, 80, 24, Some("x".into()), &HashMap::new()).await,
        )
        .await;
        assert_eq!(error.code, "vault_locked");
    }

    #[tokio::test]
    async fn key_authentication_reports_its_milestone_instead_of_hanging() {
        let state = unlocked(Database::in_memory().await.unwrap());
        let mut host = Host::new("agent-host", "127.0.0.1");
        host.username = Some("ops".into());
        host.auth_method = AuthMethod::Agent;
        HostRepo::new(state.db.pool()).upsert(&host).await.unwrap();

        let error =
            expect_error(connect_ssh(&state, host.id, 80, 24, None, &HashMap::new()).await).await;
        assert_eq!(error.code, "unsupported");
    }
}
