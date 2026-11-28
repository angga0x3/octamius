use lintas_core::{AuthMethod, GroupId, Host, HostId, IdentityId, KeyId, now_millis};
use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use crate::error::{Result, StoreError};

#[derive(Clone, Debug, Default)]
pub struct HostFilter {
    pub group_id: Option<GroupId>,
    pub query: Option<String>,
    pub tag: Option<String>,
    pub limit: u32,
}

pub struct HostRepo<'a> {
    pool: &'a SqlitePool,
}

#[derive(sqlx::FromRow)]
struct HostRow {
    id: String,
    group_id: Option<String>,
    label: String,
    hostname: String,
    port: i64,
    username: Option<String>,
    auth_method: String,
    identity_id: Option<String>,
    key_id: Option<String>,
    options_json: String,
    created_at: i64,
    updated_at: i64,
    last_connected_at: Option<i64>,
}

impl<'a> HostRepo<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn get(&self, id: HostId) -> Result<Host> {
        let row: HostRow = sqlx::query_as(
            "SELECT id, group_id, label, hostname, port, username, auth_method, identity_id,
                    key_id, options_json, created_at, updated_at, last_connected_at
             FROM hosts WHERE id = ?1 AND deleted_at IS NULL",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?
        .ok_or(StoreError::NotFound)?;

        let mut host = self.hydrate(row).await?;
        host.jump_hosts = self.jump_chain(id).await?;
        host.tags = self.tags(id).await?;
        Ok(host)
    }

    pub async fn list(&self, filter: &HostFilter) -> Result<Vec<Host>> {
        let limit = if filter.limit == 0 {
            500
        } else {
            filter.limit.min(2000)
        };
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
            "SELECT id, group_id, label, hostname, port, username, auth_method, identity_id,
                    key_id, options_json, created_at, updated_at, last_connected_at
             FROM hosts WHERE deleted_at IS NULL",
        );

        if let Some(group) = filter.group_id {
            qb.push(" AND group_id = ").push_bind(group.to_string());
        }
        if let Some(query) = filter
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
        {
            let pattern = format!("%{}%", escape_like(query));
            qb.push(" AND (label LIKE ")
                .push_bind(pattern.clone())
                .push(" ESCAPE '\\' OR hostname LIKE ")
                .push_bind(pattern)
                .push(" ESCAPE '\\')");
        }
        if let Some(tag) = filter.tag.as_deref().filter(|t| !t.is_empty()) {
            qb.push(" AND id IN (SELECT host_id FROM host_tags WHERE tag = ")
                .push_bind(tag.to_string())
                .push(")");
        }
        qb.push(" ORDER BY label COLLATE NOCASE LIMIT ")
            .push_bind(limit as i64);

        let rows: Vec<HostRow> = qb.build_query_as().fetch_all(self.pool).await?;

        let mut hosts = Vec::with_capacity(rows.len());
        for row in rows {
            let id = HostId::parse(&row.id).map_err(|_| StoreError::Corrupt("hosts.id"))?;
            let mut host = self.hydrate(row).await?;
            host.jump_hosts = self.jump_chain(id).await?;
            host.tags = self.tags(id).await?;
            hosts.push(host);
        }
        Ok(hosts)
    }

    pub async fn upsert(&self, host: &Host) -> Result<()> {
        host.validate()
            .map_err(|_| StoreError::Invalid("host failed validation"))?;
        let options = serde_json::to_string(&host.options)
            .map_err(|_| StoreError::Corrupt("host options"))?;

        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO hosts (id, group_id, label, hostname, port, username, auth_method,
                                identity_id, key_id, options_version, options_json,
                                created_at, updated_at, last_connected_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?11, ?11, ?12)
             ON CONFLICT (id) DO UPDATE SET
                group_id = excluded.group_id,
                label = excluded.label,
                hostname = excluded.hostname,
                port = excluded.port,
                username = excluded.username,
                auth_method = excluded.auth_method,
                identity_id = excluded.identity_id,
                key_id = excluded.key_id,
                options_version = excluded.options_version,
                options_json = excluded.options_json,
                updated_at = excluded.updated_at,
                last_connected_at = excluded.last_connected_at,
                deleted_at = NULL",
        )
        .bind(host.id.to_string())
        .bind(host.group_id.map(|g| g.to_string()))
        .bind(&host.label)
        .bind(&host.hostname)
        .bind(i64::from(host.port))
        .bind(&host.username)
        .bind(auth_method_str(host.auth_method))
        .bind(host.identity_id.map(|i| i.to_string()))
        .bind(host.key_id.map(|k| k.to_string()))
        .bind(&options)
        .bind(host.created_at)
        .bind(host.last_connected_at)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM host_jumps WHERE host_id = ?1")
            .bind(host.id.to_string())
            .execute(&mut *tx)
            .await?;
        for (order, jump) in host.jump_hosts.iter().enumerate() {
            if *jump == host.id {
                return Err(StoreError::Invalid("host cannot jump through itself"));
            }
            sqlx::query(
                "INSERT INTO host_jumps (host_id, jump_host_id, hop_order) VALUES (?1, ?2, ?3)",
            )
            .bind(host.id.to_string())
            .bind(jump.to_string())
            .bind(order as i64)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query("DELETE FROM host_tags WHERE host_id = ?1")
            .bind(host.id.to_string())
            .execute(&mut *tx)
            .await?;
        for tag in &host.tags {
            let tag = tag.trim();
            if tag.is_empty() {
                continue;
            }
            sqlx::query("INSERT OR IGNORE INTO host_tags (host_id, tag) VALUES (?1, ?2)")
                .bind(host.id.to_string())
                .bind(tag)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn touch_last_connected(&self, id: HostId) -> Result<()> {
        sqlx::query("UPDATE hosts SET last_connected_at = ?1 WHERE id = ?2")
            .bind(now_millis())
            .bind(id.to_string())
            .execute(self.pool)
            .await?;
        Ok(())
    }

    pub async fn soft_delete(&self, id: HostId) -> Result<()> {
        let affected =
            sqlx::query("UPDATE hosts SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")
                .bind(now_millis())
                .bind(id.to_string())
                .execute(self.pool)
                .await?
                .rows_affected();
        if affected == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    async fn hydrate(&self, row: HostRow) -> Result<Host> {
        Ok(Host {
            id: HostId::parse(&row.id).map_err(|_| StoreError::Corrupt("hosts.id"))?,
            group_id: row
                .group_id
                .map(|g| GroupId::parse(&g))
                .transpose()
                .map_err(|_| StoreError::Corrupt("hosts.group_id"))?,
            label: row.label,
            hostname: row.hostname,
            port: u16::try_from(row.port).map_err(|_| StoreError::Corrupt("hosts.port"))?,
            username: row.username,
            auth_method: parse_auth_method(&row.auth_method)
                .ok_or(StoreError::Corrupt("hosts.auth_method"))?,
            identity_id: row
                .identity_id
                .map(|i| IdentityId::parse(&i))
                .transpose()
                .map_err(|_| StoreError::Corrupt("hosts.identity_id"))?,
            key_id: row
                .key_id
                .map(|k| KeyId::parse(&k))
                .transpose()
                .map_err(|_| StoreError::Corrupt("hosts.key_id"))?,
            options: serde_json::from_str(&row.options_json)
                .map_err(|_| StoreError::Corrupt("hosts.options_json"))?,
            created_at: row.created_at,
            updated_at: row.updated_at,
            last_connected_at: row.last_connected_at,
            jump_hosts: Vec::new(),
            tags: Vec::new(),
        })
    }

    async fn jump_chain(&self, id: HostId) -> Result<Vec<HostId>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT jump_host_id FROM host_jumps WHERE host_id = ?1 ORDER BY hop_order",
        )
        .bind(id.to_string())
        .fetch_all(self.pool)
        .await?;
        ids.iter()
            .map(|id| HostId::parse(id).map_err(|_| StoreError::Corrupt("host_jumps.jump_host_id")))
            .collect()
    }

    async fn tags(&self, id: HostId) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT tag FROM host_tags WHERE host_id = ?1 ORDER BY tag")
                .bind(id.to_string())
                .fetch_all(self.pool)
                .await?,
        )
    }
}

fn auth_method_str(method: AuthMethod) -> &'static str {
    match method {
        AuthMethod::Password => "password",
        AuthMethod::Key => "key",
        AuthMethod::Agent => "agent",
        AuthMethod::KeyboardInteractive => "keyboard_interactive",
        AuthMethod::Prompt => "prompt",
    }
}

fn parse_auth_method(value: &str) -> Option<AuthMethod> {
    match value {
        "password" => Some(AuthMethod::Password),
        "key" => Some(AuthMethod::Key),
        "agent" => Some(AuthMethod::Agent),
        "keyboard_interactive" => Some(AuthMethod::KeyboardInteractive),
        "prompt" => Some(AuthMethod::Prompt),
        _ => None,
    }
}

/// `%` and `_` are wildcards in LIKE; a search for "100%" must not match
/// everything.
fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use crate::repo::groups::{GroupDefaults, GroupRepo};

    fn host(label: &str, hostname: &str) -> Host {
        Host::new(label, hostname)
    }

    #[tokio::test]
    async fn upsert_round_trips_every_field() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let mut original = host("web-01", "10.0.0.5");
        original.port = 2222;
        original.username = Some("deploy".into());
        original.auth_method = AuthMethod::Agent;
        original.tags = vec!["prod".into(), "web".into()];
        original.options.keepalive_interval_secs = Some(15);

        let jump = host("bastion", "10.0.0.1");
        repo.upsert(&jump).await.unwrap();
        original.jump_hosts = vec![jump.id];

        repo.upsert(&original).await.unwrap();
        let loaded = repo.get(original.id).await.unwrap();
        assert_eq!(loaded, original);
    }

    #[tokio::test]
    async fn re_upsert_replaces_jumps_and_tags_instead_of_appending() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let mut h = host("web", "10.0.0.5");
        h.tags = vec!["a".into(), "b".into()];
        repo.upsert(&h).await.unwrap();

        h.tags = vec!["c".into()];
        repo.upsert(&h).await.unwrap();
        let loaded = repo.get(h.id).await.unwrap();
        assert_eq!(loaded.tags, vec!["c"]);
    }

    #[tokio::test]
    async fn search_treats_like_wildcards_literally() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        repo.upsert(&host("percent", "10.0.0.1")).await.unwrap();
        repo.upsert(&host("100% cpu", "10.0.0.2")).await.unwrap();

        let found = repo
            .list(&HostFilter {
                query: Some("%".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "100% cpu");
    }

    #[tokio::test]
    async fn deleting_a_group_moves_hosts_to_the_root() {
        let db = Database::in_memory().await.unwrap();
        let groups = GroupRepo::new(db.pool());
        let hosts = HostRepo::new(db.pool());
        let group = groups
            .create(None, "Prod", "P", "#ff5b24", &GroupDefaults::default())
            .await
            .unwrap();

        let mut h = host("web", "10.0.0.5");
        h.group_id = Some(group.id);
        hosts.upsert(&h).await.unwrap();

        groups.soft_delete(group.id).await.unwrap();
        let loaded = hosts.get(h.id).await.unwrap();
        assert_eq!(loaded.group_id, None);
    }

    #[tokio::test]
    async fn deleted_hosts_disappear_from_list_and_get() {
        let db = Database::in_memory().await.unwrap();
        let repo = HostRepo::new(db.pool());
        let h = host("web", "10.0.0.5");
        repo.upsert(&h).await.unwrap();
        repo.soft_delete(h.id).await.unwrap();

        assert!(repo.list(&HostFilter::default()).await.unwrap().is_empty());
        assert!(matches!(repo.get(h.id).await, Err(StoreError::NotFound)));
    }
}
