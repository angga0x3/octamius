//! PuTTY private key (`.ppk`) reader for v2 and v3.
//!
//! M0 covers parsing and validation. Conversion to OpenSSH format needs the
//! actual key maths (and, for v3, Argon2id key derivation), which lands in M2
//! with the keychain work. Parsing first is deliberate: it is the part that
//! receives untrusted bytes, so it gets fuzzed and tested before anything
//! else touches the material.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PpkError {
    #[error("not a PuTTY key file")]
    NotPpk,
    #[error("unsupported PPK version {0}")]
    UnsupportedVersion(u8),
    #[error("malformed header: {0}")]
    Malformed(&'static str),
    #[error("base64 payload is invalid")]
    InvalidBase64,
    #[error("encrypted keys are supported from v3 only")]
    UnsupportedEncryption,
    #[error("v3 encrypted key is missing its Argon2 parameters")]
    MissingKdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PpkEncryption {
    None,
    Aes256Cbc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PpkKdf {
    Argon2id {
        memory_kib: u32,
        passes: u32,
        parallelism: u32,
        salt: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PpkKey {
    pub version: u8,
    pub key_type: String,
    pub encryption: PpkEncryption,
    pub comment: String,
    pub public_blob: Vec<u8>,
    pub private_blob: Vec<u8>,
    /// Hex string as stored in the file. Verified after decryption in M2.
    pub private_mac: String,
    pub kdf: Option<PpkKdf>,
}

impl PpkKey {
    pub fn is_encrypted(&self) -> bool {
        matches!(self.encryption, PpkEncryption::Aes256Cbc)
    }

    pub fn needs_passphrase(&self) -> bool {
        self.is_encrypted()
    }
}

/// Parses the text form of a `.ppk` file.
pub fn parse_ppk(text: &str) -> Result<PpkKey, PpkError> {
    let mut version: Option<u8> = None;
    let mut key_type: Option<String> = None;
    let mut encryption: Option<PpkEncryption> = None;
    let mut comment = String::new();
    let mut private_mac: Option<String> = None;
    let mut public_blob = Vec::new();
    let mut private_blob = Vec::new();
    let mut kdf: Option<PpkKdf> = None;

    let mut argon2: Option<(u32, u32, u32, Vec<u8>)> = None;
    let mut lines = text.lines().map(|line| line.trim_end_matches('\r'));

    while let Some(line) = lines.next() {
        let Some((key, value)) = line.split_once(':') else {
            if line.trim().is_empty() {
                continue;
            }
            // Before the version header is seen, this is simply not a PPK.
            return Err(if version.is_none() {
                PpkError::NotPpk
            } else {
                PpkError::Malformed("line without a colon")
            });
        };
        let key = key.trim();
        let value = value.trim();

        match key {
            "PuTTY-User-Key-File-3" | "PuTTY-User-Key-File-2" | "PuTTY-User-Key-File-1" => {
                let parsed = key.rsplit('-').next().and_then(|v| v.parse::<u8>().ok());
                let parsed = parsed.ok_or(PpkError::Malformed("version"))?;
                if version.replace(parsed).is_some() {
                    return Err(PpkError::Malformed("duplicate version header"));
                }
                key_type = Some(value.to_string());
            }
            "Encryption" => {
                encryption = Some(match value {
                    "none" => PpkEncryption::None,
                    "aes256-cbc" => PpkEncryption::Aes256Cbc,
                    _ => return Err(PpkError::Malformed("unknown encryption scheme")),
                });
            }
            "Comment" => comment = value.to_string(),
            "Public-Lines" => {
                let count = parse_count(value)?;
                public_blob = read_base64_block(&mut lines, count)?;
            }
            "Private-Lines" => {
                let count = parse_count(value)?;
                private_blob = read_base64_block(&mut lines, count)?;
            }
            "Private-MAC" => private_mac = Some(value.to_string()),
            "Key-Derivation" => {
                if value != "Argon2id" {
                    return Err(PpkError::Malformed("unsupported key derivation"));
                }
            }
            "Argon2-Memory" => argon2.get_or_insert((0, 0, 0, Vec::new())).0 = parse_count(value)?,
            "Argon2-Passes" => argon2.get_or_insert((0, 0, 0, Vec::new())).1 = parse_count(value)?,
            "Argon2-Parallelism" => {
                argon2.get_or_insert((0, 0, 0, Vec::new())).2 = parse_count(value)?;
            }
            "Argon2-Salt" => {
                let salt = base64_decode(value.as_bytes())?;
                argon2.get_or_insert((0, 0, 0, Vec::new())).3 = salt;
            }
            _ => {}
        }
    }

    let version = version.ok_or(PpkError::NotPpk)?;
    if !(2..=3).contains(&version) {
        return Err(PpkError::UnsupportedVersion(version));
    }
    let encryption = encryption.ok_or(PpkError::Malformed("missing Encryption header"))?;
    let key_type = key_type.ok_or(PpkError::Malformed("missing key type"))?;
    let private_mac = private_mac.ok_or(PpkError::Malformed("missing Private-MAC"))?;

    if public_blob.is_empty() || private_blob.is_empty() {
        return Err(PpkError::Malformed("missing key blob"));
    }
    if encryption == PpkEncryption::Aes256Cbc && version < 3 {
        return Err(PpkError::UnsupportedEncryption);
    }
    if version == 3 && encryption == PpkEncryption::Aes256Cbc {
        let (memory, passes, parallelism, salt) = argon2.ok_or(PpkError::MissingKdf)?;
        if memory == 0 || passes == 0 || parallelism == 0 || salt.is_empty() {
            return Err(PpkError::MissingKdf);
        }
        kdf = Some(PpkKdf::Argon2id {
            memory_kib: memory,
            passes,
            parallelism,
            salt,
        });
    }

    Ok(PpkKey {
        version,
        key_type,
        encryption,
        comment,
        public_blob,
        private_blob,
        private_mac,
        kdf,
    })
}

fn parse_count(value: &str) -> Result<u32, PpkError> {
    value
        .parse::<u32>()
        .map_err(|_| PpkError::Malformed("line count is not a number"))
}

fn read_base64_block<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    count: u32,
) -> Result<Vec<u8>, PpkError> {
    // A hostile file can claim 4 billion lines; cap at something a real key
    // would never reach before allocating.
    if count > 4096 {
        return Err(PpkError::Malformed("line count out of range"));
    }
    let mut joined = String::with_capacity(count as usize * 70);
    for _ in 0..count {
        let line = lines
            .next()
            .ok_or(PpkError::Malformed("truncated base64 block"))?;
        joined.push_str(line.trim());
    }
    base64_decode(joined.as_bytes())
}

fn base64_decode(input: &[u8]) -> Result<Vec<u8>, PpkError> {
    fn sextet(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for &c in input {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            break;
        }
        let value = sextet(c).ok_or(PpkError::InvalidBase64)?;
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V2_ED25519: &str = "PuTTY-User-Key-File-2: ssh-ed25519\n\
Encryption: none\n\
Comment: kartika@laptop\n\
Public-Lines: 2\n\
AAAAC3NzaC1lZDI1NTE5AAAAIKq7c0Q0m1p8Zi1n3rJ4sT0uY2w9vX6zL5mN4oP7qR8s\n\
extraPublicLine==\n\
Private-Lines: 2\n\
AAAAIKq7c0Q0m1p8Zi1n3rJ4sT0uY2w9vX6zL5mN4oP7qR8s\n\
privateBlobLine==\n\
Private-MAC: deadbeefcafebabe\n";

    const V3_ARGON: &str = "PuTTY-User-Key-File-3: ssh-rsa\n\
Encryption: aes256-cbc\n\
Comment: encrypted key\n\
Key-Derivation: Argon2id\n\
Argon2-Memory: 8192\n\
Argon2-Passes: 13\n\
Argon2-Parallelism: 1\n\
Argon2-Salt: AAECAwQFBgcICQoLDA0ODw==\n\
Public-Lines: 1\n\
AAAAB3NzaC1yc2E=\n\
Private-Lines: 1\n\
AAAAgQ==\n\
Private-MAC: 0123456789abcdef\n";

    #[test]
    fn parses_an_unencrypted_v2_key() {
        let key = parse_ppk(V2_ED25519).unwrap();
        assert_eq!(key.version, 2);
        assert_eq!(key.key_type, "ssh-ed25519");
        assert_eq!(key.encryption, PpkEncryption::None);
        assert_eq!(key.comment, "kartika@laptop");
        assert!(!key.needs_passphrase());
        assert_eq!(key.private_mac, "deadbeefcafebabe");
        assert!(!key.public_blob.is_empty());
    }

    #[test]
    fn parses_an_argon2_encrypted_v3_key() {
        let key = parse_ppk(V3_ARGON).unwrap();
        assert_eq!(key.version, 3);
        assert!(key.is_encrypted());
        assert!(key.needs_passphrase());
        match key.kdf {
            Some(PpkKdf::Argon2id {
                memory_kib,
                passes,
                parallelism,
                salt,
            }) => {
                assert_eq!((memory_kib, passes, parallelism), (8192, 13, 1));
                assert_eq!(salt.len(), 16);
            }
            None => panic!("expected Argon2 parameters"),
        }
    }

    #[test]
    fn rejects_a_file_that_is_not_a_ppk() {
        assert_eq!(
            parse_ppk("-----BEGIN OPENSSH PRIVATE KEY-----\n").unwrap_err(),
            PpkError::NotPpk
        );
    }

    #[test]
    fn rejects_v1() {
        let v1 = V2_ED25519.replace("File-2", "File-1");
        assert_eq!(parse_ppk(&v1).unwrap_err(), PpkError::UnsupportedVersion(1));
    }

    #[test]
    fn rejects_encrypted_v2() {
        let v2 = V2_ED25519.replace("Encryption: none", "Encryption: aes256-cbc");
        assert_eq!(parse_ppk(&v2).unwrap_err(), PpkError::UnsupportedEncryption);
    }

    #[test]
    fn rejects_v3_encryption_without_argon2_parameters() {
        let broken = V3_ARGON
            .lines()
            .filter(|line| !line.starts_with("Argon2-"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse_ppk(&broken).unwrap_err(), PpkError::MissingKdf);
    }

    #[test]
    fn a_truncated_line_count_errors_instead_of_panicking() {
        let broken = V2_ED25519.replace("Private-Lines: 2", "Private-Lines: 5");
        assert!(matches!(parse_ppk(&broken), Err(PpkError::Malformed(_))));
    }

    #[test]
    fn an_absurd_line_count_is_refused() {
        let broken = V2_ED25519.replace("Public-Lines: 2", "Public-Lines: 4294967295");
        assert!(matches!(parse_ppk(&broken), Err(PpkError::Malformed(_))));
    }

    #[test]
    fn invalid_base64_is_rejected() {
        let broken = V2_ED25519.replace("AAAAIKq7c0Q0", "!!!!IKq7c0Q0");
        assert_eq!(parse_ppk(&broken).unwrap_err(), PpkError::InvalidBase64);
    }
}
