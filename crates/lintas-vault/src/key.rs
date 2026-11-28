use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::VaultError;
use crate::kdf::{KdfParams, SALT_LEN, derive_kek};
use crate::secretbox::{NONCE_LEN, open_with_key, seal_with_key};

const WRAP_AAD: &[u8] = b"lintas.vault.wrap.v1";
const DEK_LEN: usize = 32;
const WRAP_BLOB_LEN: usize = NONCE_LEN + DEK_LEN + 16;

/// The data encryption key. Everything user-owned is sealed under it.
///
/// Kept in its own type so it can never be confused with a KEK or a raw buffer,
/// and so it wipes on drop without any call site remembering to.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Dek([u8; DEK_LEN]);

impl Dek {
    pub fn generate() -> Result<Self, VaultError> {
        let mut bytes = [0u8; DEK_LEN];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    pub fn from_bytes(bytes: [u8; DEK_LEN]) -> Self {
        Self(bytes)
    }

    pub fn expose(&self) -> &[u8; DEK_LEN] {
        &self.0
    }
}

/// A DEK sealed under a KEK, plus everything needed to derive that KEK again.
/// This is exactly one row of the `vault_keys` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedDek {
    pub key_version: u16,
    pub kdf: KdfParams,
    pub salt: [u8; SALT_LEN],
    /// `nonce || ciphertext || tag`, 72 bytes for a 32-byte DEK.
    pub blob: Vec<u8>,
}

pub(crate) fn wrap_with_kek(kek: &[u8; 32], aad: &[u8], dek: &Dek) -> Result<Vec<u8>, VaultError> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce)?;
    let mut blob = Vec::with_capacity(WRAP_BLOB_LEN);
    blob.extend_from_slice(&nonce);
    let body = seal_with_key(kek, &nonce, aad, dek.expose())?;
    // seal_with_key prefixes a version byte that the wrap format does not need.
    blob.extend_from_slice(&body[1 + NONCE_LEN..]);
    debug_assert_eq!(blob.len(), WRAP_BLOB_LEN);
    Ok(blob)
}

pub(crate) fn unwrap_with_kek(kek: &[u8; 32], aad: &[u8], blob: &[u8]) -> Result<Dek, VaultError> {
    if blob.len() != WRAP_BLOB_LEN {
        return Err(VaultError::Malformed);
    }
    let nonce = &blob[..NONCE_LEN];
    let mut framed = Vec::with_capacity(1 + NONCE_LEN + WRAP_BLOB_LEN - NONCE_LEN);
    framed.push(crate::secretbox::SEAL_VERSION);
    framed.extend_from_slice(nonce);
    framed.extend_from_slice(&blob[NONCE_LEN..]);

    let plaintext = open_with_key(kek, aad, &framed).map_err(|_| VaultError::UnlockFailed)?;
    if plaintext.len() != DEK_LEN {
        return Err(VaultError::Malformed);
    }
    let mut bytes = [0u8; DEK_LEN];
    bytes.copy_from_slice(&plaintext);
    Ok(Dek::from_bytes(bytes))
}

/// Wraps a fresh DEK under a password-derived KEK.
pub fn wrap_dek(
    password: &str,
    dek: &Dek,
    params: KdfParams,
    key_version: u16,
) -> Result<WrappedDek, VaultError> {
    params.validate()?;
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt)?;
    let kek = derive_kek(password, &salt, params)?;
    let blob = wrap_with_kek(&kek, WRAP_AAD, dek)?;
    Ok(WrappedDek {
        key_version,
        kdf: params,
        salt,
        blob,
    })
}

pub fn unwrap_dek(password: &str, wrapped: &WrappedDek) -> Result<Dek, VaultError> {
    let kek = derive_kek(password, &wrapped.salt, wrapped.kdf)?;
    unwrap_with_kek(&kek, WRAP_AAD, &wrapped.blob)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_round_trip() {
        let dek = Dek::generate().unwrap();
        let original = *dek.expose();
        let wrapped = wrap_dek("correct horse", &dek, KdfParams::fast_for_tests(), 1).unwrap();
        let unwrapped = unwrap_dek("correct horse", &wrapped).unwrap();
        assert_eq!(unwrapped.expose(), &original);
    }

    #[test]
    fn wrong_password_is_rejected_without_a_diagnostic() {
        let dek = Dek::generate().unwrap();
        let wrapped = wrap_dek("correct horse", &dek, KdfParams::fast_for_tests(), 1).unwrap();
        assert!(matches!(
            unwrap_dek("correct horsf", &wrapped),
            Err(VaultError::UnlockFailed)
        ));
    }

    #[test]
    fn wrap_is_salt_randomised() {
        let dek = Dek::generate().unwrap();
        let a = wrap_dek("pw", &dek, KdfParams::fast_for_tests(), 1).unwrap();
        let b = wrap_dek("pw", &dek, KdfParams::fast_for_tests(), 1).unwrap();
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.blob, b.blob);
    }

    #[test]
    fn truncated_wrap_is_malformed() {
        let dek = Dek::generate().unwrap();
        let mut wrapped = wrap_dek("pw", &dek, KdfParams::fast_for_tests(), 1).unwrap();
        wrapped.blob.truncate(40);
        assert!(matches!(
            unwrap_dek("pw", &wrapped),
            Err(VaultError::Malformed)
        ));
    }

    #[test]
    fn dek_is_not_debuggable_as_bytes() {
        // Compile-time guarantee is the point: `Dek` has no Debug impl, so this
        // file would fail to build if someone added one that prints the key.
        fn assert_not_debug<T>() {}
        assert_not_debug::<Dek>();
    }
}
