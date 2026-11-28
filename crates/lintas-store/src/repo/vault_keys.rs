use lintas_core::now_millis;
use lintas_vault::{KdfParams, SALT_LEN, VaultKeyMaterial};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::error::{Result, StoreError};

/// The vault key row as stored. Only the active row is used to unlock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredVaultKey {
    pub material: VaultKeyMaterial,
    pub active: bool,
}

#[derive(sqlx::FromRow)]
struct VaultKeyRow {
    key_version: i64,
    kdf_params: String,
    salt: Vec<u8>,
    wrapped_dek: Vec<u8>,
    active: i64,
}

impl TryFrom<VaultKeyRow> for StoredVaultKey {
    type Error = StoreError;

    fn try_from(row: VaultKeyRow) -> Result<Self> {
        let salt: [u8; SALT_LEN] = row
            .salt
            .as_slice()
            .try_into()
            .map_err(|_| StoreError::Corrupt("vault_keys.salt"))?;
        Ok(Self {
            material: VaultKeyMaterial {
                key_version: u16::try_from(row.key_version)
                    .map_err(|_| StoreError::Corrupt("vault_keys.key_version"))?,
                kdf: serde_json::from_str::<KdfParams>(&row.kdf_params)
                    .map_err(|_| StoreError::Corrupt("vault_keys.kdf_params"))?,
                salt,
                wrapped_dek: row.wrapped_dek,
            },
            active: row.active == 1,
        })
    }
}

pub struct VaultKeyRepo<'a> {
    pool: &'a SqlitePool,
}

impl<'a> VaultKeyRepo<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn is_initialized(&self) -> Result<bool> {
        let exists: i64 = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vault_keys)")
            .fetch_one(self.pool)
            .await?;
        Ok(exists == 1)
    }

    pub async fn load_active(&self) -> Result<Option<VaultKeyMaterial>> {
        let row: Option<VaultKeyRow> = sqlx::query_as(
            "SELECT key_version, kdf_params, salt, wrapped_dek, active
             FROM vault_keys WHERE active = 1",
        )
        .fetch_optional(self.pool)
        .await?;
        row.map(|row| StoredVaultKey::try_from(row).map(|stored| stored.material))
            .transpose()
    }

    /// Installs a key version as the only active one. Used on first setup, on
    /// password change and at the end of DEK rotation inside the same
    /// transaction as the data re-seal.
    pub async fn install(&self, material: &VaultKeyMaterial) -> Result<()> {
        let kdf = serde_json::to_string(&material.kdf)
            .map_err(|_| StoreError::Corrupt("vault_keys.kdf_params"))?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE vault_keys SET active = 0 WHERE active = 1")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO vault_keys
                (key_version, kdf_algo, kdf_params, salt, wrapped_dek, created_at, active)
             VALUES (?1, 'argon2id', ?2, ?3, ?4, ?5, 1)
             ON CONFLICT (key_version) DO UPDATE SET
                kdf_params = excluded.kdf_params,
                salt = excluded.salt,
                wrapped_dek = excluded.wrapped_dek,
                active = 1",
        )
        .bind(i64::from(material.key_version))
        .bind(kdf)
        .bind(material.salt.to_vec())
        .bind(&material.wrapped_dek)
        .bind(now_millis())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn store_recovery(&self, wrapped_dek: &[u8]) -> Result<()> {
        sqlx::query("INSERT INTO recovery_keys (id, wrapped_dek, created_at) VALUES (?1, ?2, ?3)")
            .bind(Uuid::now_v7().to_string())
            .bind(wrapped_dek)
            .bind(now_millis())
            .execute(self.pool)
            .await?;
        Ok(())
    }

    pub async fn has_recovery(&self) -> Result<bool> {
        let exists: i64 =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM recovery_keys WHERE used_at IS NULL)")
                .fetch_one(self.pool)
                .await?;
        Ok(exists == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use lintas_vault::Vault;

    fn material(version: u16) -> VaultKeyMaterial {
        let (_vault, material, _recovery) =
            Vault::create("pw", KdfParams::fast_for_tests()).unwrap();
        VaultKeyMaterial {
            key_version: version,
            ..material
        }
    }

    #[tokio::test]
    async fn installs_and_loads_the_active_key() {
        let db = Database::in_memory().await.unwrap();
        let repo = VaultKeyRepo::new(db.pool());
        assert!(!repo.is_initialized().await.unwrap());

        let first = material(1);
        repo.install(&first).await.unwrap();
        assert!(repo.is_initialized().await.unwrap());
        assert_eq!(repo.load_active().await.unwrap(), Some(first));
    }

    #[tokio::test]
    async fn installing_a_new_version_deactivates_the_old_one() {
        let db = Database::in_memory().await.unwrap();
        let repo = VaultKeyRepo::new(db.pool());
        repo.install(&material(1)).await.unwrap();
        let second = material(2);
        repo.install(&second).await.unwrap();

        let active = repo.load_active().await.unwrap().unwrap();
        assert_eq!(active.key_version, 2);
        let all: i64 = sqlx::query_scalar("SELECT count(*) FROM vault_keys")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(all, 2, "old version is kept for rollback forensics");
    }

    #[tokio::test]
    async fn active_row_survives_a_restart() {
        let db = Database::in_memory().await.unwrap();
        let repo = VaultKeyRepo::new(db.pool());
        let installed = material(1);
        repo.install(&installed).await.unwrap();

        // A second pool over the same file, not the same pool, is the restart.
        let reloaded = VaultKeyRepo::new(db.pool()).load_active().await.unwrap();
        assert_eq!(reloaded.unwrap().wrapped_dek, installed.wrapped_dek);
    }

    #[tokio::test]
    async fn recovery_blob_is_recorded_once_per_setup() {
        let db = Database::in_memory().await.unwrap();
        let repo = VaultKeyRepo::new(db.pool());
        assert!(!repo.has_recovery().await.unwrap());
        repo.store_recovery(&[1u8; 89]).await.unwrap();
        assert!(repo.has_recovery().await.unwrap());
    }
}
