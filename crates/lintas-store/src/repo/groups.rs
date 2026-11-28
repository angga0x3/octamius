use lintas_core::{GroupId, now_millis};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::error::{Result, StoreError};

/// Settings a group passes down to its children. Nearest wins; a value set on a
/// child overrides its ancestors.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GroupDefaults {
    pub username: Option<String>,
    pub identity_id: Option<GroupId>,
    pub port: Option<u16>,
    pub keepalive_interval_secs: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: GroupId,
    pub parent_id: Option<GroupId>,
    pub name: String,
    /// Short badge shown on the route map, 1-2 characters.
    pub code: String,
    /// Line colour used by the sidebar and the route map.
    pub color: String,
    pub defaults: GroupDefaults,
    pub sort_order: i32,
}

#[derive(sqlx::FromRow)]
struct GroupRow {
    id: String,
    parent_id: Option<String>,
    name: String,
    code: String,
    color: String,
    defaults_json: String,
    sort_order: i64,
}

impl TryFrom<GroupRow> for Group {
    type Error = StoreError;

    fn try_from(row: GroupRow) -> Result<Self> {
        Ok(Self {
            id: GroupId::parse(&row.id).map_err(|_| StoreError::Corrupt("group.id"))?,
            parent_id: row
                .parent_id
                .map(|id| GroupId::parse(&id))
                .transpose()
                .map_err(|_| StoreError::Corrupt("group.parent_id"))?,
            name: row.name,
            code: row.code,
            color: row.color,
            defaults: serde_json::from_str(&row.defaults_json)
                .map_err(|_| StoreError::Corrupt("group.defaults_json"))?,
            sort_order: row.sort_order as i32,
        })
    }
}

pub struct GroupRepo<'a> {
    pool: &'a SqlitePool,
}

impl<'a> GroupRepo<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn create(
        &self,
        parent_id: Option<GroupId>,
        name: &str,
        code: &str,
        color: &str,
        defaults: &GroupDefaults,
    ) -> Result<Group> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid("group name must not be empty"));
        }
        if !color.starts_with('#') || color.len() != 7 {
            return Err(StoreError::Invalid("group colour must be #rrggbb"));
        }
        let code: String = code
            .trim()
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase();
        let code = if code.is_empty() {
            name.chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string()
        } else {
            code
        };
        if let Some(parent) = parent_id
            && self.get(parent).await.is_err()
        {
            return Err(StoreError::NotFound);
        }
        let id = GroupId::new();
        let now = now_millis();
        sqlx::query(
            "INSERT INTO groups (id, parent_id, name, defaults_json, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
        )
        .bind(id.to_string())
        .bind(parent_id.map(|p| p.to_string()))
        .bind(name)
        .bind(serde_json::to_string(defaults).map_err(|_| StoreError::Corrupt("defaults"))?)
        .bind(now)
        .execute(self.pool)
        .await?;

        Ok(Group {
            id,
            parent_id,
            name: name.to_string(),
            code,
            color: color.to_string(),
            defaults: defaults.clone(),
            sort_order: 0,
        })
    }

    pub async fn get(&self, id: GroupId) -> Result<Group> {
        let row: GroupRow = sqlx::query_as(
            "SELECT id, parent_id, name, code, color, defaults_json, sort_order
             FROM groups WHERE id = ?1 AND deleted_at IS NULL",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?
        .ok_or(StoreError::NotFound)?;
        row.try_into()
    }

    pub async fn list(&self) -> Result<Vec<Group>> {
        let rows: Vec<GroupRow> = sqlx::query_as(
            "SELECT id, parent_id, name, code, color, defaults_json, sort_order
             FROM groups WHERE deleted_at IS NULL
             ORDER BY sort_order, name COLLATE NOCASE",
        )
        .fetch_all(self.pool)
        .await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// Reparenting is where a naive tree becomes a loop that hangs the UI, so
    /// the check runs against the database, not against an in-memory snapshot.
    pub async fn set_parent(&self, id: GroupId, new_parent: Option<GroupId>) -> Result<()> {
        if let Some(parent) = new_parent {
            if parent == id {
                return Err(StoreError::Invalid("group cannot be its own parent"));
            }
            let would_cycle: i64 = sqlx::query_scalar(
                "WITH RECURSIVE ancestors (id, parent_id) AS (
                     SELECT id, parent_id FROM groups WHERE id = ?1
                     UNION ALL
                     SELECT g.id, g.parent_id FROM groups g JOIN ancestors a ON g.id = a.parent_id
                 )
                 SELECT EXISTS (SELECT 1 FROM ancestors WHERE id = ?2)",
            )
            .bind(parent.to_string())
            .bind(id.to_string())
            .fetch_one(self.pool)
            .await?;
            if would_cycle == 1 {
                return Err(StoreError::Invalid("group move would create a cycle"));
            }
        }
        sqlx::query("UPDATE groups SET parent_id = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(new_parent.map(|p| p.to_string()))
            .bind(now_millis())
            .bind(id.to_string())
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Walks from the given group to the root, letting the nearest value win.
    pub async fn resolve_defaults(&self, id: Option<GroupId>) -> Result<GroupDefaults> {
        let mut merged = GroupDefaults::default();
        let mut cursor = id;
        let mut hops = 0;
        while let Some(group_id) = cursor {
            if hops >= 64 {
                return Err(StoreError::Corrupt("group hierarchy deeper than 64 levels"));
            }
            let group = self.get(group_id).await?;
            merge(&mut merged, &group.defaults);
            cursor = group.parent_id;
            hops += 1;
        }
        Ok(merged)
    }

    /// Soft delete. Children keep their `parent_id` and become roots: a tombstone
    /// must not cascade, or a sync delete would take unrelated subtrees with it.
    pub async fn soft_delete(&self, id: GroupId) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE groups SET parent_id = NULL WHERE parent_id = ?1")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE groups SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")
            .bind(now_millis())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE hosts SET group_id = NULL WHERE group_id = ?1")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn merge(into: &mut GroupDefaults, from: &GroupDefaults) {
    if into.username.is_none() {
        into.username.clone_from(&from.username);
    }
    if into.identity_id.is_none() {
        into.identity_id = from.identity_id;
    }
    if into.port.is_none() {
        into.port = from.port;
    }
    if into.keepalive_interval_secs.is_none() {
        into.keepalive_interval_secs = from.keepalive_interval_secs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn nested_defaults_inherit_from_the_nearest_ancestor() {
        let db = Database::in_memory().await.unwrap();
        let repo = GroupRepo::new(db.pool());

        let root = repo
            .create(
                None,
                "Prod",
                "P",
                "#ff5b24",
                &GroupDefaults {
                    username: Some("deploy".into()),
                    port: Some(2222),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let child = repo
            .create(
                Some(root.id),
                "Web",
                "W",
                "#59d8ff",
                &GroupDefaults {
                    port: Some(22022),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        let resolved = repo.resolve_defaults(Some(child.id)).await.unwrap();
        assert_eq!(resolved.username.as_deref(), Some("deploy"));
        assert_eq!(resolved.port, Some(22022), "nearest ancestor wins");
    }

    #[tokio::test]
    async fn reparenting_into_a_descendant_is_refused() {
        let db = Database::in_memory().await.unwrap();
        let repo = GroupRepo::new(db.pool());
        let a = repo
            .create(None, "A", "A", "#ff5b24", &GroupDefaults::default())
            .await
            .unwrap();
        let b = repo
            .create(Some(a.id), "B", "B", "#ffb224", &GroupDefaults::default())
            .await
            .unwrap();
        let c = repo
            .create(Some(b.id), "C", "C", "#59d8ff", &GroupDefaults::default())
            .await
            .unwrap();

        assert!(repo.set_parent(a.id, Some(c.id)).await.is_err());
        assert!(repo.set_parent(a.id, Some(a.id)).await.is_err());
        repo.set_parent(c.id, None).await.unwrap();
    }

    #[tokio::test]
    async fn deleting_a_group_does_not_take_children_with_it() {
        let db = Database::in_memory().await.unwrap();
        let repo = GroupRepo::new(db.pool());
        let parent = repo
            .create(None, "P", "P", "#ff5b24", &GroupDefaults::default())
            .await
            .unwrap();
        let child = repo
            .create(
                Some(parent.id),
                "C",
                "C",
                "#ffb224",
                &GroupDefaults::default(),
            )
            .await
            .unwrap();

        repo.soft_delete(parent.id).await.unwrap();
        let listed = repo.list().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, child.id);
        assert_eq!(listed[0].parent_id, None);
    }
}
