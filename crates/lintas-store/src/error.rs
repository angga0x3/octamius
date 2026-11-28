use thiserror::Error;

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("vault error: {0}")]
    Vault(#[from] lintas_vault::VaultError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("row contains invalid data: {0}")]
    Corrupt(&'static str),
    #[error("record not found")]
    NotFound,
    #[error("invalid input: {0}")]
    Invalid(&'static str),
}
