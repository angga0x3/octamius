use lintas_core::now_millis;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::error::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownHostRecord {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub public_key: String,
    pub fingerprint_sha256: String,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
}

pub struct KnownHostRepo<'a> {
    pool: &'a SqlitePool,
}

#[derive(sqlx::FromRow)]
struct KnownHostRow {
    host: String,
    port: i64,
    key_type: String,
    public_key: String,
    fingerprint_sha256: String,
    first_seen_at: i64,
    last_seen_at: i64,
}

impl<'a> KnownHostRepo<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    /// Returns the live fingerprint for this host+port+algorithm, if any.
    ///
    /// Comparing fingerprints is the caller's job, but only against this value:
    /// a "close enough" check (same host, any algorithm) is how downgrade
    /// attacks sneak through.
    pub async fn active_fingerprint(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
    ) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT fingerprint_sha256 FROM known_hosts
             WHERE host = ?1 AND port = ?2 AND key_type = ?3 AND superseded_at IS NULL",
        )
        .bind(host)
        .bind(i64::from(port))
        .bind(key_type)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn list_active(&self, host: &str, port: u16) -> Result<Vec<KnownHostRecord>> {
        let rows: Vec<KnownHostRow> = sqlx::query_as(
            "SELECT host, port, key_type, public_key, fingerprint_sha256, first_seen_at, last_seen_at
             FROM known_hosts
             WHERE host = ?1 AND port = ?2 AND superseded_at IS NULL
             ORDER BY key_type",
        )
        .bind(host)
        .bind(i64::from(port))
        .fetch_all(self.pool)
        .await?;

        rows.into_iter()
            .map(|row| {
                Ok(KnownHostRecord {
                    host: row.host,
                    port: u16::try_from(row.port)
                        .map_err(|_| crate::StoreError::Corrupt("known_hosts.port"))?,
                    key_type: row.key_type,
                    public_key: row.public_key,
                    fingerprint_sha256: row.fingerprint_sha256,
                    first_seen_at: row.first_seen_at,
                    last_seen_at: row.last_seen_at,
                })
            })
            .collect()
    }

    /// Trusts a key. A key that differs from the live one supersedes it rather
    /// than replacing the row, so the previous fingerprint stays on record.
    pub async fn accept(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        public_key: &str,
        fingerprint_sha256: &str,
    ) -> Result<()> {
        if !fingerprint_sha256.starts_with("SHA256:") {
            return Err(crate::StoreError::Invalid(
                "fingerprint must be in OpenSSH SHA256: form",
            ));
        }
        let now = now_millis();
        let mut tx = self.pool.begin().await?;

        sqlx::query(
            "UPDATE known_hosts SET superseded_at = ?1
             WHERE host = ?2 AND port = ?3 AND key_type = ?4 AND superseded_at IS NULL
               AND fingerprint_sha256 <> ?5",
        )
        .bind(now)
        .bind(host)
        .bind(i64::from(port))
        .bind(key_type)
        .bind(fingerprint_sha256)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO known_hosts
                (id, host, port, key_type, public_key, fingerprint_sha256, first_seen_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT DO NOTHING",
        )
        .bind(Uuid::now_v7().to_string())
        .bind(host)
        .bind(i64::from(port))
        .bind(key_type)
        .bind(public_key)
        .bind(fingerprint_sha256)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE known_hosts SET last_seen_at = ?1
             WHERE host = ?2 AND port = ?3 AND key_type = ?4
               AND superseded_at IS NULL AND fingerprint_sha256 = ?5",
        )
        .bind(now)
        .bind(host)
        .bind(i64::from(port))
        .bind(key_type)
        .bind(fingerprint_sha256)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// "Forget this host": every live key for the host becomes historical, so
    /// the next connection prompts again with a fresh fingerprint.
    pub async fn forget(&self, host: &str, port: u16) -> Result<u64> {
        let affected = sqlx::query(
            "UPDATE known_hosts SET superseded_at = ?1
             WHERE host = ?2 AND port = ?3 AND superseded_at IS NULL",
        )
        .bind(now_millis())
        .bind(host)
        .bind(i64::from(port))
        .execute(self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    #[tokio::test]
    async fn first_contact_is_unknown_then_trusted() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        assert_eq!(
            repo.active_fingerprint("h", 22, "ssh-ed25519")
                .await
                .unwrap(),
            None
        );

        repo.accept("h", 22, "ssh-ed25519", "AAAAC3", "SHA256:abc")
            .await
            .unwrap();
        assert_eq!(
            repo.active_fingerprint("h", 22, "ssh-ed25519")
                .await
                .unwrap(),
            Some("SHA256:abc".to_string())
        );
    }

    #[tokio::test]
    async fn reaccepting_the_same_key_is_idempotent() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        repo.accept("h", 22, "ssh-ed25519", "AAAAC3", "SHA256:abc")
            .await
            .unwrap();
        repo.accept("h", 22, "ssh-ed25519", "AAAAC3", "SHA256:abc")
            .await
            .unwrap();
        let active = repo.list_active("h", 22).await.unwrap();
        assert_eq!(active.len(), 1);
    }

    #[tokio::test]
    async fn a_changed_key_supersedes_and_keeps_history() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        repo.accept("h", 22, "ssh-ed25519", "OLD", "SHA256:old")
            .await
            .unwrap();
        repo.accept("h", 22, "ssh-ed25519", "NEW", "SHA256:new")
            .await
            .unwrap();

        assert_eq!(
            repo.active_fingerprint("h", 22, "ssh-ed25519")
                .await
                .unwrap(),
            Some("SHA256:new".to_string())
        );
        let history: i64 = sqlx::query_scalar("SELECT count(*) FROM known_hosts WHERE host = 'h'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(history, 2, "old key must stay on record");
    }

    #[tokio::test]
    async fn keys_are_scoped_per_port_and_algorithm() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        repo.accept("h", 22, "ssh-ed25519", "A", "SHA256:a")
            .await
            .unwrap();
        assert_eq!(
            repo.active_fingerprint("h", 2222, "ssh-ed25519")
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            repo.active_fingerprint("h", 22, "rsa-sha2-512")
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn forget_clears_the_live_key() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        repo.accept("h", 22, "ssh-ed25519", "A", "SHA256:a")
            .await
            .unwrap();
        assert_eq!(repo.forget("h", 22).await.unwrap(), 1);
        assert_eq!(
            repo.active_fingerprint("h", 22, "ssh-ed25519")
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn rejects_a_fingerprint_that_is_not_openssh_shaped() {
        let db = Database::in_memory().await.unwrap();
        let repo = KnownHostRepo::new(db.pool());
        assert!(
            repo.accept("h", 22, "ssh-ed25519", "A", "md5:aa:bb")
                .await
                .is_err()
        );
    }
}
