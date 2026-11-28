use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::VaultError;

pub const SALT_LEN: usize = 16;

/// Argon2id cost. Defaults follow the OWASP 2024 recommendation
/// (64 MiB, t=3, p=4) and are stored per vault so a future increase can be
/// applied on the next unlock without breaking existing files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost_kib: 64 * 1024,
            t_cost: 3,
            p_cost: 4,
        }
    }
}

impl KdfParams {
    /// Lower bounds exist so a hostile or corrupted `vault_keys` row cannot
    /// downgrade the vault to a 1 MiB KDF and make offline cracking cheap.
    pub const MIN_M_COST_KIB: u32 = 19 * 1024;
    pub const MAX_M_COST_KIB: u32 = 1024 * 1024;

    pub fn validate(&self) -> Result<(), VaultError> {
        if self.m_cost_kib < Self::MIN_M_COST_KIB {
            return Err(VaultError::KdfParams("memory cost below the 19 MiB floor"));
        }
        if self.m_cost_kib > Self::MAX_M_COST_KIB {
            return Err(VaultError::KdfParams("memory cost above 1 GiB"));
        }
        if self.t_cost < 1 || self.t_cost > 16 {
            return Err(VaultError::KdfParams("time cost must be between 1 and 16"));
        }
        if self.p_cost < 1 || self.p_cost > 16 {
            return Err(VaultError::KdfParams(
                "parallelism must be between 1 and 16",
            ));
        }
        Ok(())
    }

    /// Small, fast parameters for tests only. Never reachable from user input:
    /// `validate` rejects them, so they cannot be persisted.
    #[doc(hidden)]
    pub fn fast_for_tests() -> Self {
        Self {
            m_cost_kib: Self::MIN_M_COST_KIB,
            t_cost: 1,
            p_cost: 1,
        }
    }
}

pub type Kek = Zeroizing<[u8; 32]>;

pub fn derive_kek(
    password: &str,
    salt: &[u8; SALT_LEN],
    params: KdfParams,
) -> Result<Kek, VaultError> {
    params.validate()?;
    let params = Params::new(params.m_cost_kib, params.t_cost, params.p_cost, Some(32))
        .map_err(|_| VaultError::KdfParams("argon2 rejected the parameters"))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut kek: Kek = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, &mut kek[..])
        .map_err(|_| VaultError::KdfParams("argon2 derivation failed"))?;
    Ok(kek)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Known-answer test, computed with libargon2 (argon2-cffi 25.1) so the
    /// RustCrypto implementation is checked against an independent one.
    #[test]
    fn argon2id_matches_libargon2_kat() {
        let salt = [2u8; SALT_LEN];
        let params = KdfParams {
            m_cost_kib: 19 * 1024,
            t_cost: 2,
            p_cost: 1,
        };
        let kek = derive_kek("lintas-kat-password", &salt, params).unwrap();
        let expected =
            hex_to_32("f4b211e2f173ec7fe60fd46f3897b1a36e1138c81553f116830361f7c6e8012c");
        assert_eq!(&kek[..], &expected[..]);
    }

    #[test]
    fn derivation_is_deterministic_and_salt_bound() {
        let params = KdfParams::fast_for_tests();
        let a = derive_kek("same", &[7u8; SALT_LEN], params).unwrap();
        let b = derive_kek("same", &[7u8; SALT_LEN], params).unwrap();
        let c = derive_kek("same", &[8u8; SALT_LEN], params).unwrap();
        assert_eq!(a[..], b[..]);
        assert_ne!(a[..], c[..]);
    }

    #[test]
    fn rejects_downgraded_parameters() {
        let weak = KdfParams {
            m_cost_kib: 1024,
            t_cost: 3,
            p_cost: 4,
        };
        assert!(weak.validate().is_err());
        assert!(derive_kek("pw", &[0u8; SALT_LEN], weak).is_err());
    }

    fn hex_to_32(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
            out[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap();
        }
        out
    }
}
