use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use zeroize::Zeroizing;

use crate::error::VaultError;

/// Wire format of a sealed value: `version || nonce || ciphertext || tag`.
///
/// The version byte exists so a future move to a different AEAD can be detected
/// instead of producing garbage.
pub const SEAL_VERSION: u8 = 1;
pub const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const MIN_BLOB_LEN: usize = 1 + NONCE_LEN + TAG_LEN;

pub(crate) fn seal_with_key(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut out = Vec::with_capacity(1 + NONCE_LEN + plaintext.len() + TAG_LEN);
    out.push(SEAL_VERSION);
    out.extend_from_slice(nonce);
    let body = cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::DecryptFailed)?;
    out.extend_from_slice(&body);
    Ok(out)
}

pub(crate) fn open_with_key(
    key: &[u8; 32],
    aad: &[u8],
    blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if blob.len() < MIN_BLOB_LEN {
        return Err(VaultError::Malformed);
    }
    if blob[0] != SEAL_VERSION {
        return Err(VaultError::Malformed);
    }
    let nonce = XNonce::from_slice(&blob[1..1 + NONCE_LEN]);
    let cipher = XChaCha20Poly1305::new(key.into());
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &blob[1 + NONCE_LEN..],
                aad,
            },
        )
        .map_err(|_| VaultError::DecryptFailed)?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypts one field. The `aad` must come from [`crate::FieldAad`] so the
/// ciphertext is bound to a specific table, column and row.
pub fn seal(dek: &crate::Dek, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce)?;
    seal_with_key(dek.expose(), &nonce, aad, plaintext)
}

pub fn open(dek: &crate::Dek, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    open_with_key(dek.expose(), aad, blob)
}

/// Re-encrypts an existing field under a new DEK, keeping the same AAD. Used by
/// DEK rotation, which walks every sealed column in one transaction.
pub fn reseal(
    old: &crate::Dek,
    new: &crate::Dek,
    aad: &[u8],
    blob: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let plaintext = open(old, aad, blob)?;
    seal(new, aad, &plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dek;

    fn dek() -> Dek {
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = i as u8;
        }
        Dek::from_bytes(bytes)
    }

    /// Known-answer test, computed with libsodium (PyNaCl 1.6) so the RustCrypto
    /// implementation is checked against an independent one.
    #[test]
    fn xchacha20poly1305_matches_libsodium_kat() {
        let key: [u8; 32] = core::array::from_fn(|i| i as u8);
        let nonce: [u8; NONCE_LEN] = core::array::from_fn(|i| 0x40 + i as u8);
        let aad = b"lintas.vault.field.v1\x00hosts\x00password_enc\x00019a0b3c";
        let plaintext = b"correct horse battery staple";

        let blob = seal_with_key(&key, &nonce, aad, plaintext).unwrap();
        let expected = "b7567702b5830d36e79bf5cdcabc07f3e6cec8b66a7920ee0b419120494ec5877a53e2729348faee8dc757d3";
        assert_eq!(hex(&blob[1 + NONCE_LEN..]), expected);

        let opened = open_with_key(&key, aad, &blob).unwrap();
        assert_eq!(&opened[..], plaintext);
    }

    #[test]
    fn aad_binds_ciphertext_to_its_cell() {
        let dek = dek();
        let blob = seal(&dek, b"hosts:password:row-a", b"hunter2").unwrap();
        assert!(open(&dek, b"hosts:password:row-a", &blob).is_ok());
        assert!(matches!(
            open(&dek, b"hosts:password:row-b", &blob),
            Err(VaultError::DecryptFailed)
        ));
    }

    #[test]
    fn tampering_is_rejected() {
        let dek = dek();
        let blob = seal(&dek, b"aad", b"secret").unwrap();
        for index in [0usize, 1, 20, blob.len() - 1] {
            let mut broken = blob.clone();
            broken[index] ^= 0x01;
            assert!(
                open(&dek, b"aad", &broken).is_err(),
                "byte {index} accepted"
            );
        }
    }

    #[test]
    fn nonces_are_unique_per_seal() {
        let dek = dek();
        let a = seal(&dek, b"aad", b"same").unwrap();
        let b = seal(&dek, b"aad", b"same").unwrap();
        assert_ne!(a[1..1 + NONCE_LEN], b[1..1 + NONCE_LEN]);
        assert_ne!(a, b);
    }

    #[test]
    fn reseal_moves_a_field_to_a_new_dek() {
        let old = dek();
        let new = Dek::from_bytes([0xAA; 32]);
        let blob = seal(&old, b"aad", b"value").unwrap();
        let moved = reseal(&old, &new, b"aad", &blob).unwrap();
        assert!(open(&new, b"aad", &moved).is_ok());
        assert!(open(&old, b"aad", &moved).is_err());
    }

    #[test]
    fn truncated_blobs_are_malformed() {
        assert!(matches!(
            open(&dek(), b"aad", &[SEAL_VERSION; 10]),
            Err(VaultError::Malformed)
        ));
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
