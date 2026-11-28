use zeroize::Zeroizing;

use crate::aad::FieldAad;
use crate::error::VaultError;
use crate::kdf::{KdfParams, SALT_LEN};
use crate::key::{Dek, WrappedDek, unwrap_dek, wrap_dek};
use crate::secretbox::{open, reseal, seal};

/// The `vault_keys` row, without the ciphertexts it protects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultKeyMaterial {
    pub key_version: u16,
    pub kdf: KdfParams,
    pub salt: [u8; SALT_LEN],
    pub wrapped_dek: Vec<u8>,
}

impl VaultKeyMaterial {
    pub fn to_wrapped(&self) -> WrappedDek {
        WrappedDek {
            key_version: self.key_version,
            kdf: self.kdf,
            salt: self.salt,
            blob: self.wrapped_dek.clone(),
        }
    }

    pub fn from_wrapped(wrapped: &WrappedDek) -> Self {
        Self {
            key_version: wrapped.key_version,
            kdf: wrapped.kdf,
            salt: wrapped.salt,
            wrapped_dek: wrapped.blob.clone(),
        }
    }
}

/// An unlocked vault. Dropping it wipes the DEK; there is no `Clone` because a
/// second live copy of the key is a second thing to forget to wipe.
pub struct Vault {
    dek: Dek,
    key_version: u16,
}

impl Vault {
    /// Creates a new vault with a fresh DEK and a fresh recovery key.
    ///
    /// The recovery key is returned to the caller exactly once so the UI can
    /// make the user write it down. Losing it is recoverable only by having
    /// written it down.
    pub fn create(
        password: &str,
        params: KdfParams,
    ) -> Result<(Self, VaultKeyMaterial, crate::RecoveryKey), VaultError> {
        if password.is_empty() {
            return Err(VaultError::KdfParams("master password must not be empty"));
        }
        let dek = Dek::generate()?;
        let recovery = crate::RecoveryKey::generate()?;
        let wrapped = wrap_dek(password, &dek, params, 1)?;
        let material = VaultKeyMaterial::from_wrapped(&wrapped);
        Ok((
            Self {
                dek,
                key_version: material.key_version,
            },
            material,
            recovery,
        ))
    }

    pub fn unlock(password: &str, material: &VaultKeyMaterial) -> Result<Self, VaultError> {
        let dek = unwrap_dek(password, &material.to_wrapped())?;
        Ok(Self {
            dek,
            key_version: material.key_version,
        })
    }

    /// Unlocks from a DEK recovered by a recovery key or a platform-bound key.
    pub fn from_dek(dek: Dek, key_version: u16) -> Self {
        Self { dek, key_version }
    }

    pub fn key_version(&self) -> u16 {
        self.key_version
    }

    /// Re-wraps the same DEK under a new password. O(1): no user data is
    /// re-encrypted, which is the whole point of keeping a DEK separate.
    pub fn change_password(
        &self,
        new_password: &str,
        params: KdfParams,
    ) -> Result<VaultKeyMaterial, VaultError> {
        if new_password.is_empty() {
            return Err(VaultError::KdfParams("master password must not be empty"));
        }
        let wrapped = wrap_dek(new_password, &self.dek, params, self.key_version)?;
        Ok(VaultKeyMaterial::from_wrapped(&wrapped))
    }

    /// Generates a new DEK and bumps the key version. Callers must re-seal every
    /// field with [`Vault::reseal_field`] in the same transaction, then swap the
    /// `vault_keys` row.
    pub fn rotate_dek(
        &self,
        password: &str,
        params: KdfParams,
    ) -> Result<(Self, VaultKeyMaterial), VaultError> {
        let next_version = self
            .key_version
            .checked_add(1)
            .ok_or(VaultError::Malformed)?;
        let dek = Dek::generate()?;
        let wrapped = wrap_dek(password, &dek, params, next_version)?;
        let material = VaultKeyMaterial::from_wrapped(&wrapped);
        Ok((
            Self {
                dek,
                key_version: next_version,
            },
            material,
        ))
    }

    /// Seals the DEK under a recovery key, for storage next to the vault. The
    /// recovered DEK opens every field, which is why this blob is as sensitive as
    /// the master password.
    pub fn wrap_for_recovery(&self, recovery: &crate::RecoveryKey) -> Result<Vec<u8>, VaultError> {
        recovery.wrap_dek(&self.dek)
    }

    pub fn seal_field(&self, aad: &FieldAad<'_>, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
        seal(&self.dek, &aad.encode()?, plaintext)
    }

    pub fn open_field(
        &self,
        aad: &FieldAad<'_>,
        blob: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        open(&self.dek, &aad.encode()?, blob)
    }

    pub fn reseal_field(
        &self,
        next: &Vault,
        aad: &FieldAad<'_>,
        blob: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        reseal(&self.dek, &next.dek, &aad.encode()?, blob)
    }

    /// Explicit lock. `drop` does the same, but naming it makes the call site
    /// obvious in review.
    pub fn lock(self) {}
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("key_version", &self.key_version)
            .field("dek", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> KdfParams {
        KdfParams::fast_for_tests()
    }

    #[test]
    fn create_unlock_round_trip() {
        let (vault, material, _recovery) = Vault::create("master", fast()).unwrap();
        let sealed = vault
            .seal_field(&FieldAad::new("hosts", "password_enc", "row"), b"pw")
            .unwrap();
        drop(vault);

        let reopened = Vault::unlock("master", &material).unwrap();
        let opened = reopened
            .open_field(&FieldAad::new("hosts", "password_enc", "row"), &sealed)
            .unwrap();
        assert_eq!(&opened[..], b"pw");
    }

    #[test]
    fn change_password_is_o1_and_keeps_data_readable() {
        let (vault, material, _recovery) = Vault::create("old", fast()).unwrap();
        let sealed = vault
            .seal_field(&FieldAad::new("hosts", "password_enc", "row"), b"pw")
            .unwrap();

        let rotated = vault.change_password("new", fast()).unwrap();
        assert_eq!(
            rotated.key_version, material.key_version,
            "version must not move"
        );
        assert!(Vault::unlock("old", &rotated).is_err());

        let reopened = Vault::unlock("new", &rotated).unwrap();
        assert!(
            reopened
                .open_field(&FieldAad::new("hosts", "password_enc", "row"), &sealed)
                .is_ok()
        );
    }

    #[test]
    fn rotate_dek_requires_resealing() {
        let (vault, _material, _recovery) = Vault::create("pw", fast()).unwrap();
        let aad = FieldAad::new("hosts", "password_enc", "row");
        let sealed = vault.seal_field(&aad, b"pw").unwrap();

        let (next, material) = vault.rotate_dek("pw", fast()).unwrap();
        assert_eq!(material.key_version, 2);
        assert!(
            next.open_field(&aad, &sealed).is_err(),
            "old DEK must not open new-era data"
        );

        let moved = vault.reseal_field(&next, &aad, &sealed).unwrap();
        assert!(next.open_field(&aad, &moved).is_ok());
    }

    #[test]
    fn recovery_key_restores_access_to_sealed_data() {
        let (vault, material, recovery) = Vault::create("forgotten", fast()).unwrap();
        let aad = FieldAad::new("ssh_keys", "private_key_enc", "k1");
        let sealed = vault
            .seal_field(&aad, b"-----BEGIN OPENSSH PRIVATE KEY-----")
            .unwrap();
        let blob = recovery.wrap_dek(&vault.dek).unwrap();
        drop(vault);

        let dek = recovery.unwrap_dek(&blob).unwrap();
        let restored = Vault::from_dek(dek, material.key_version);
        assert_eq!(
            &restored.open_field(&aad, &sealed).unwrap()[..],
            b"-----BEGIN OPENSSH PRIVATE KEY-----"
        );
    }

    #[test]
    fn empty_master_password_is_refused() {
        assert!(Vault::create("", fast()).is_err());
    }

    #[test]
    fn debug_does_not_print_the_dek() {
        let (vault, _material, _recovery) = Vault::create("pw", fast()).unwrap();
        let rendered = format!("{vault:?}");
        assert!(rendered.contains("redacted"));
    }
}
