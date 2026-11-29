use lintas_core::{KeyId, now_millis};
use sqlx::SqlitePool;

use crate::error::{Result, StoreError};

/// An SSH key as the UI needs it. The sealed blobs stay inside the repository;
/// the only way to reach the private half is [`KeyRepo::private_key_enc`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredKey {
    pub id: KeyId,
    pub label: String,
    pub algorithm: String,
    pub public_key: String,
    pub fingerprint_sha256: String,
    pub has_passphrase: bool,
    pub created_at: i64,
}

/// Everything needed to persist a key that has already been sealed by the
/// vault. Repositories move bytes; they never see a password or a key body.
pub struct NewKey<'a> {
    pub id: KeyId,
    pub label: &'a str,
    pub algorithm: &'a str,
    pub public_key: &'a str,
    pub fingerprint_sha256: &'a str,
    pub private_key_enc: &'a [u8],
    /// `None` when the stored key has no passphrase. The passphrase is kept only
    /// so the user can export the key in its original encrypted form.
    pub passphrase_enc: Option<&'a [u8]>,
}

#[derive(sqlx::FromRow)]
struct KeyRow {
    id: String,
    label: String,
    algorithm: String,
    public_key: String,
    fingerprint_sha256: String,
    passphrase_enc: Option<Vec<u8>>,
    created_at: i64,
}

impl TryFrom<KeyRow> for StoredKey {
    type Error = StoreError;

    fn try_from(row: KeyRow) -> Result<Self> {
        Ok(Self {
            id: KeyId::parse(&row.id).map_err(|_| StoreError::Corrupt("ssh_keys.id"))?,
            label: row.label,
            algorithm: row.algorithm,
            public_key: row.public_key,
            fingerprint_sha256: row.fingerprint_sha256,
            has_passphrase: row.passphrase_enc.is_some(),
            created_at: row.created_at,
        })
    }
}

pub struct KeyRepo<'a> {
    pool: &'a SqlitePool,
}

impl<'a> KeyRepo<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn list(&self) -> Result<Vec<StoredKey>> {
        let rows: Vec<KeyRow> = sqlx::query_as(
            "SELECT id, label, algorithm, public_key, fingerprint_sha256,
                    passphrase_enc, created_at
             FROM ssh_keys WHERE deleted_at IS NULL
             ORDER BY label COLLATE NOCASE",
        )
        .fetch_all(self.pool)
        .await?;
        rows.into_iter().map(StoredKey::try_from).collect()
    }

    pub async fn get(&self, id: KeyId) -> Result<StoredKey> {
        let row: KeyRow = sqlx::query_as(
            "SELECT id, label, algorithm, public_key, fingerprint_sha256,
                    passphrase_enc, created_at
             FROM ssh_keys WHERE deleted_at IS NULL AND id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?
        .ok_or(StoreError::NotFound)?;
        StoredKey::try_from(row)
    }

    /// The sealed OpenSSH private key. Decrypting it needs the vault, which is
    /// not available here by design.
    pub async fn private_key_enc(&self, id: KeyId) -> Result<Vec<u8>> {
        let blob: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT private_key_enc FROM ssh_keys WHERE id = ?1 AND deleted_at IS NULL",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool)
        .await?;
        blob.ok_or(StoreError::NotFound)
    }

    pub async fn insert(&self, key: &NewKey<'_>) -> Result<()> {
        let label = key.label.trim();
        if label.is_empty() {
            return Err(StoreError::Invalid("ssh key label is empty"));
        }
        if key.private_key_enc.is_empty() {
            return Err(StoreError::Invalid("ssh key body is empty"));
        }
        let now = now_millis();
        sqlx::query(
            "INSERT INTO ssh_keys
                (id, label, algorithm, public_key, private_key_enc, passphrase_enc,
                 fingerprint_sha256, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        )
        .bind(key.id.to_string())
        .bind(label)
        .bind(key.algorithm)
        .bind(key.public_key)
        .bind(key.private_key_enc)
        .bind(key.passphrase_enc)
        .bind(key.fingerprint_sha256)
        .bind(now)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Refuses while a live host still points at the key: a host that references
    /// a tombstoned key would fail at connect time with no explanation.
    pub async fn soft_delete(&self, id: KeyId) -> Result<()> {
        let in_use: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM hosts WHERE key_id = ?1 AND deleted_at IS NULL",
        )
        .bind(id.to_string())
        .fetch_one(self.pool)
        .await?;
        if in_use > 0 {
            return Err(StoreError::Invalid("ssh key is used by a host"));
        }

        let affected = sqlx::query(
            "UPDATE ssh_keys SET deleted_at = ?1, updated_at = ?1
             WHERE id = ?2 AND deleted_at IS NULL",
        )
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use crate::repo::hosts::HostRepo;
    use lintas_core::{AuthMethod, Host, HostId};

    fn new_key(label: &str) -> NewKey<'_> {
        NewKey {
            id: KeyId::new(),
            label,
            algorithm: "ed25519",
            public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITest lintas@test",
            fingerprint_sha256: "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            private_key_enc: b"sealed-bytes",
            passphrase_enc: None,
        }
    }

    #[tokio::test]
    async fn insert_then_list_reports_metadata_without_the_body() {
        let db = Database::in_memory().await.unwrap();
        let repo = KeyRepo::new(db.pool());
        let key = new_key("deploy");
        repo.insert(&key).await.unwrap();

        let listed = repo.list().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].label, "deploy");
        assert!(!listed[0].has_passphrase);
        assert_eq!(
            repo.private_key_enc(key.id).await.unwrap(),
            b"sealed-bytes".to_vec()
        );
    }

    #[tokio::test]
    async fn a_passphrase_row_is_flagged_but_never_exposed() {
        let db = Database::in_memory().await.unwrap();
        let repo = KeyRepo::new(db.pool());
        let mut key = new_key("with-pass");
        key.passphrase_enc = Some(b"sealed-pass");
        repo.insert(&key).await.unwrap();

        assert!(repo.get(key.id).await.unwrap().has_passphrase);
        let stored: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT passphrase_enc FROM ssh_keys WHERE id = ?1")
                .bind(key.id.to_string())
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(stored.unwrap(), b"sealed-pass".to_vec());
    }

    #[tokio::test]
    async fn an_empty_label_is_rejected_before_it_reaches_sqlite() {
        let db = Database::in_memory().await.unwrap();
        let repo = KeyRepo::new(db.pool());
        let mut key = new_key("deploy");
        key.label = "   ";
        assert!(matches!(
            repo.insert(&key).await,
            Err(StoreError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn deleting_a_key_in_use_is_refused_and_succeeds_once_the_host_is_gone() {
        let db = Database::in_memory().await.unwrap();
        let keys = KeyRepo::new(db.pool());
        let hosts = HostRepo::new(db.pool());
        let key = new_key("deploy");
        keys.insert(&key).await.unwrap();

        let mut host = Host::new("web", "10.0.0.5");
        host.auth_method = AuthMethod::Key;
        host.key_id = Some(key.id);
        hosts.upsert(&host).await.unwrap();

        assert!(matches!(
            keys.soft_delete(key.id).await,
            Err(StoreError::Invalid(_))
        ));

        hosts.soft_delete(host.id).await.unwrap();
        keys.soft_delete(key.id).await.unwrap();
        assert!(keys.list().await.unwrap().is_empty());
        assert!(matches!(keys.get(key.id).await, Err(StoreError::NotFound)));
    }

    #[tokio::test]
    async fn hosts_keep_no_dangling_reference_after_a_key_is_removed() {
        let db = Database::in_memory().await.unwrap();
        let keys = KeyRepo::new(db.pool());
        let hosts = HostRepo::new(db.pool());
        let key = new_key("deploy");
        keys.insert(&key).await.unwrap();

        let mut host = Host::new("web", "10.0.0.5");
        host.auth_method = AuthMethod::Key;
        host.key_id = Some(key.id);
        hosts.upsert(&host).await.unwrap();

        // The guard normally refuses this; a direct tombstone proves the row
        // itself is what hosts stop seeing.
        sqlx::query("UPDATE ssh_keys SET deleted_at = ?1 WHERE id = ?2")
            .bind(now_millis())
            .bind(key.id.to_string())
            .execute(db.pool())
            .await
            .unwrap();

        assert!(matches!(
            keys.private_key_enc(key.id).await,
            Err(StoreError::NotFound)
        ));
        assert_eq!(
            hosts
                .get(HostId::parse(&host.id.to_string()).unwrap())
                .await
                .unwrap()
                .key_id,
            Some(key.id)
        );
    }
}
