use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid input: {0}")]
    Invalid(&'static str),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("vault is locked")]
    VaultLocked,
    #[error("storage error: {0}")]
    Store(String),
    #[error("ssh error: {0}")]
    Ssh(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
