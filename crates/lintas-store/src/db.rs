use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, SqlitePool};
use tracing::debug;

use crate::error::Result;

/// Owns the connection pool and the schema version.
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Opens (or creates) the database file and brings the schema up to date.
    pub async fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("temp_store", "memory")
            .disable_statement_logging();
        Self::connect(options, 5).await
    }

    /// In-memory database for tests. One connection, because each SQLite
    /// `:memory:` connection would otherwise get its own empty database.
    pub async fn in_memory() -> Result<Self> {
        let options: SqliteConnectOptions = "sqlite::memory:".parse()?;
        Self::connect(
            options
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
                .disable_statement_logging(),
            1,
        )
        .await
    }

    async fn connect(options: SqliteConnectOptions, max_connections: u32) -> Result<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;
        debug!("database ready");
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Flushes WAL contents before shutdown so a USB-stick install or a hard
    /// power cut right after quit does not lose the last write.
    pub async fn close(self) {
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await
            .ok();
        self.pool.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrations_apply_to_an_empty_database() {
        let db = Database::in_memory().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
                .fetch_all(db.pool())
                .await
                .unwrap();
        for expected in [
            "hosts",
            "vault_keys",
            "known_hosts",
            "app_state",
            "_sqlx_migrations",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table {expected}"
            );
        }
    }

    #[tokio::test]
    async fn foreign_keys_are_enforced() {
        let db = Database::in_memory().await.unwrap();
        let result = sqlx::query(
            "INSERT INTO hosts (id, label, hostname, auth_method, created_at, updated_at)
             VALUES ('h1', 'x', 'y', 'prompt', 0, 0)",
        )
        .execute(db.pool())
        .await;
        assert!(result.is_ok(), "baseline insert should work");

        let orphan = sqlx::query(
            "INSERT INTO host_jumps (host_id, jump_host_id, hop_order) VALUES ('h1', 'nope', 1)",
        )
        .execute(db.pool())
        .await;
        assert!(
            orphan.is_err(),
            "foreign key must reject an unknown jump host"
        );
    }

    #[tokio::test]
    async fn only_one_active_vault_key_is_allowed() {
        let db = Database::in_memory().await.unwrap();
        let insert = |version: i64, active: i64| {
            sqlx::query(
                "INSERT INTO vault_keys (key_version, kdf_algo, kdf_params, salt, wrapped_dek, created_at, active)
                 VALUES (?1, 'argon2id', '{}', zeroblob(16), zeroblob(72), 0, ?2)",
            )
            .bind(version)
            .bind(active)
            .execute(db.pool())
        };
        assert!(insert(1, 1).await.is_ok());
        assert!(
            insert(2, 1).await.is_err(),
            "second active key must be rejected"
        );
        assert!(insert(2, 0).await.is_ok());
    }
}
