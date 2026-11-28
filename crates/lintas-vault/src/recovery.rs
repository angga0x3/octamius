use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::VaultError;
use crate::kdf::SALT_LEN;
use crate::key::{Dek, unwrap_with_kek, wrap_with_kek};
use crate::secretbox::NONCE_LEN;

const RECOVERY_AAD: &[u8] = b"lintas.recovery.wrap.v1";
const RECOVERY_INFO: &[u8] = b"lintas.recovery.kek.v1";
const PAYLOAD_LEN: usize = 32;
const CHECKSUM_LEN: usize = 2;
const DECODED_LEN: usize = PAYLOAD_LEN + CHECKSUM_LEN;
/// ceil(34 bytes * 8 bits / 5) == 55 characters, 11 groups of 5.
pub const RECOVERY_PHRASE_LEN: usize = 55;
const GROUP: usize = 5;
const BLOB_VERSION: u8 = 1;
const BLOB_LEN: usize = 1 + SALT_LEN + NONCE_LEN + PAYLOAD_LEN + 16;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A printable key that can unwrap the DEK when the master password is lost.
///
/// Without this, a forgotten master password means every saved host and key is
/// gone with no recovery path. Crockford base32 is used because it survives
/// being read off a screen or written down: no I, L, O or U, and the decoder
/// accepts the common confusions.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; PAYLOAD_LEN]);

impl RecoveryKey {
    pub fn generate() -> Result<Self, VaultError> {
        let mut key = [0u8; PAYLOAD_LEN];
        getrandom::fill(&mut key)?;
        Ok(Self(key))
    }

    pub fn from_phrase(phrase: &str) -> Result<Self, VaultError> {
        let cleaned: Vec<u8> = phrase
            .chars()
            .filter(|c| !matches!(c, '-' | ' ' | '\t' | '\n' | '\r'))
            .filter_map(|c| {
                let upper = c.to_ascii_uppercase();
                if !upper.is_ascii() {
                    return None;
                }
                Some(match upper {
                    'I' | 'L' => b'1',
                    'O' => b'0',
                    other => other as u8,
                })
            })
            .collect();

        if cleaned.len() != RECOVERY_PHRASE_LEN {
            return Err(VaultError::RecoveryPhrase);
        }

        let mut buffer: u32 = 0;
        let mut bits: u32 = 0;
        let mut decoded = Vec::with_capacity(DECODED_LEN);
        for byte in cleaned {
            let value = decode_char(byte).ok_or(VaultError::RecoveryPhrase)?;
            buffer = (buffer << 5) | u32::from(value);
            bits += 5;
            while bits >= 8 {
                bits -= 8;
                decoded.push(((buffer >> bits) & 0xff) as u8);
            }
        }
        // 55 chars carry 275 bits; the trailing 3 are padding and must be zero,
        // otherwise two different phrases would decode to the same key.
        if bits > 0 && buffer & ((1 << bits) - 1) != 0 {
            return Err(VaultError::RecoveryPhrase);
        }
        if decoded.len() != DECODED_LEN {
            return Err(VaultError::RecoveryPhrase);
        }

        let (payload, checksum) = decoded.split_at(PAYLOAD_LEN);
        if checksum_of(payload) != checksum {
            return Err(VaultError::RecoveryPhrase);
        }

        let mut key = [0u8; PAYLOAD_LEN];
        key.copy_from_slice(payload);
        Ok(Self(key))
    }

    pub fn phrase(&self) -> String {
        let mut bytes = [0u8; DECODED_LEN];
        bytes[..PAYLOAD_LEN].copy_from_slice(&self.0);
        bytes[PAYLOAD_LEN..].copy_from_slice(&checksum_of(&self.0));

        let encoded = encode_bytes(&bytes);
        encoded
            .as_bytes()
            .chunks(GROUP)
            .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
            .collect::<Vec<_>>()
            .join("-")
    }

    /// Seals the DEK under a key derived from this recovery phrase.
    pub fn wrap_dek(&self, dek: &Dek) -> Result<Vec<u8>, VaultError> {
        let mut salt = [0u8; SALT_LEN];
        getrandom::fill(&mut salt)?;
        let kek = self.derive_kek(&salt);

        let sealed = wrap_with_kek(&kek, RECOVERY_AAD, dek)?;
        let mut blob = Vec::with_capacity(BLOB_LEN);
        blob.push(BLOB_VERSION);
        blob.extend_from_slice(&salt);
        blob.extend_from_slice(&sealed);
        debug_assert_eq!(blob.len(), BLOB_LEN);
        Ok(blob)
    }

    pub fn unwrap_dek(&self, blob: &[u8]) -> Result<Dek, VaultError> {
        if blob.len() != BLOB_LEN || blob[0] != BLOB_VERSION {
            return Err(VaultError::Malformed);
        }
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&blob[1..1 + SALT_LEN]);
        let kek = self.derive_kek(&salt);
        unwrap_with_kek(&kek, RECOVERY_AAD, &blob[1 + SALT_LEN..])
            .map_err(|_| VaultError::RecoveryPhrase)
    }

    fn derive_kek(&self, salt: &[u8; SALT_LEN]) -> Zeroizing<[u8; 32]> {
        let hk = Hkdf::<Sha256>::new(Some(salt), &self.0);
        let mut kek = Zeroizing::new([0u8; 32]);
        // expand cannot fail for a 32-byte output with a valid info string.
        let _ = hk.expand(RECOVERY_INFO, &mut kek[..]);
        kek
    }
}

impl std::fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(<redacted>)")
    }
}

fn checksum_of(payload: &[u8]) -> [u8; CHECKSUM_LEN] {
    let digest = Sha256::digest(payload);
    [digest[0], digest[1]]
}

fn encode_bytes(data: &[u8]) -> String {
    let mut out = String::with_capacity(RECOVERY_PHRASE_LEN);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 0x1f) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 0x1f) as usize] as char);
    }
    out
}

fn decode_char(c: u8) -> Option<u8> {
    ALPHABET.iter().position(|&a| a == c).map(|i| i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_round_trips_and_fits_the_expected_shape() {
        let key = RecoveryKey::generate().unwrap();
        let phrase = key.phrase();
        assert_eq!(
            phrase.len(),
            RECOVERY_PHRASE_LEN + 10,
            "11 groups, 10 dashes"
        );
        let parsed = RecoveryKey::from_phrase(&phrase).unwrap();
        assert_eq!(parsed.0, key.0);
    }

    #[test]
    fn phrase_tolerates_human_transcription() {
        let key = RecoveryKey::generate().unwrap();
        let phrase = key.phrase().to_lowercase().replace('-', " ");
        let parsed = RecoveryKey::from_phrase(&phrase).unwrap();
        assert_eq!(parsed.0, key.0);
    }

    #[test]
    fn single_character_change_is_rejected() {
        let key = RecoveryKey::generate().unwrap();
        let phrase = key.phrase();
        let mut chars: Vec<char> = phrase.chars().collect();
        let index = 3;
        chars[index] = if chars[index] == '0' { '1' } else { '0' };
        let tampered: String = chars.into_iter().collect();
        assert!(RecoveryKey::from_phrase(&tampered).is_err());
    }

    #[test]
    fn wrong_length_is_rejected() {
        assert!(RecoveryKey::from_phrase("TOOSHORT").is_err());
    }

    #[test]
    fn unwraps_the_dek_and_nothing_else_does() {
        let dek = Dek::generate().unwrap();
        let expected = *dek.expose();
        let key = RecoveryKey::generate().unwrap();
        let blob = key.wrap_dek(&dek).unwrap();

        let recovered = key.unwrap_dek(&blob).unwrap();
        assert_eq!(recovered.expose(), &expected);

        let other = RecoveryKey::generate().unwrap();
        assert!(other.unwrap_dek(&blob).is_err());
    }
}
