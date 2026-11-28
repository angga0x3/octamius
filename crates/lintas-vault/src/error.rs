use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("invalid KDF parameters: {0}")]
    KdfParams(&'static str),
    #[error("vault key material is malformed")]
    Malformed,
    /// Wrong password and corrupted wrapped key are the same failure on
    /// purpose: distinguishing them hands an attacker an oracle.
    #[error("could not unlock the vault")]
    UnlockFailed,
    #[error("ciphertext rejected: wrong key, tampered data, or wrong associated data")]
    DecryptFailed,
    #[error("associated data component is invalid: {0}")]
    InvalidAad(&'static str),
    #[error("recovery phrase is invalid")]
    RecoveryPhrase,
    #[error("random number generator failed")]
    Random,
}

impl From<getrandom::Error> for VaultError {
    fn from(_: getrandom::Error) -> Self {
        VaultError::Random
    }
}
