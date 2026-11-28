use lintas_core::{AuthMethod, GroupId, Host, HostId};
use lintas_store::HostFilter;
use lintas_store::repo::groups::{GroupDefaults, GroupRepo};
use lintas_store::repo::hosts::HostRepo;
use lintas_store::repo::vault_keys::VaultKeyRepo;
use lintas_vault::{KdfParams, Vault};
use serde::{Deserialize, Serialize};
use tauri::State;
use zeroize::Zeroizing;

use crate::state::AppState;

pub type CmdResult<T> = Result<T, CommandError>;

/// Serializable error. The frontend switches on `code`, never on the message,
/// so wording can change without breaking behaviour.
#[derive(Debug, Serialize)]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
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