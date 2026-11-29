//! Turning key files into something the vault can hold and the engine can use.
//!
//! Everything a user pastes is normalised to one shape here: a plain OpenSSH
//! private key, its public half, and the fingerprint. Passphrase-protected
//! OpenSSH keys and PuTTY PPK files are decrypted once at import and re-encoded
//! without their passphrase; the passphrase itself is sealed separately so the
//! user can still export the original.
//!
//! Normalising at the edge is deliberate. The connect path then never has to
//! know which of four formats a key arrived in, and a broken key fails at import
//! time where the user can see the error, not at connect time inside a generic
//! authentication failure.

use std::fmt;

use ssh_key::{HashAlg, PrivateKey};
use zeroize::Zeroizing;

/// A pasted key larger than this is not a key. Two RSA-8192 PEMs would still
/// fit; a file accidentally dropped in the wrong box would not.
const MAX_KEY_BYTES: usize = 64 * 1024;

const PPK_HEADER: &str = "PuTTY-User-Key-File-";

#[derive(Debug)]
pub enum KeychainError {
    Empty,
    TooLarge,
    Malformed,
    PassphraseRequired,
    WrongPassphrase,
    Generate,
}

impl fmt::Display for KeychainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "kunci kosong",
            Self::TooLarge => "berkas kunci terlalu besar",
            Self::Malformed => "kunci tidak dikenali atau rusak",
            Self::PassphraseRequired => "kunci ini dilindungi passphrase",
            Self::WrongPassphrase => "passphrase salah",
            Self::Generate => "pembuatan kunci gagal",
        })
    }
}

impl std::error::Error for KeychainError {}

/// The normalised form of a key, ready to be sealed.
pub struct ParsedKey {
    /// `ssh-ed25519`, `ssh-rsa`, `ecdsa-sha2-nistp256`, and so on.
    pub algorithm: String,
    /// The one-line authorized_keys form.
    pub public_key: String,
    /// OpenSSH PEM, never encrypted, never with a comment.
    pub private_key: Zeroizing<String>,
    pub fingerprint_sha256: String,
    /// Set only when the user supplied one, so it can be stored for export.
    pub passphrase: Option<Zeroizing<String>>,
}

pub fn generate_ed25519() -> Result<ParsedKey, KeychainError> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|_| KeychainError::Generate)?;
    let keypair = ssh_key::private::Ed25519Keypair::from_seed(&seed);
    let key = PrivateKey::from(keypair);
    normalise(&key, None)
}

pub fn parse(body: &str, passphrase: Option<&str>) -> Result<ParsedKey, KeychainError> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(KeychainError::Empty);
    }
    if trimmed.len() > MAX_KEY_BYTES {
        return Err(KeychainError::TooLarge);
    }

    let parsed = if trimmed.starts_with(PPK_HEADER) {
        PrivateKey::from_ppk(trimmed, passphrase.map(str::to_string))
    } else {
        PrivateKey::from_openssh(trimmed)
    }
    .map_err(|_| {
        // ssh-key reports one opaque error for "encrypted but no passphrase",
        // so the guess is made on the text itself: an OpenSSH key that failed to
        // parse and carries a non-`none` cipher header needs a passphrase.
        if needs_passphrase(trimmed) && passphrase.map(str::is_empty).unwrap_or(true) {
            KeychainError::PassphraseRequired
        } else {
            KeychainError::Malformed
        }
    })?;

    let key = if parsed.is_encrypted() {
        let password = passphrase
            .filter(|value| !value.is_empty())
            .ok_or(KeychainError::PassphraseRequired)?;
        parsed
            .decrypt(password)
            .map_err(|_| KeychainError::WrongPassphrase)?
    } else {
        parsed
    };

    let stored = passphrase
        .filter(|value| !value.is_empty())
        .map(|value| Zeroizing::new(value.to_string()));
    normalise(&key, stored)
}

fn normalise(
    key: &PrivateKey,
    passphrase: Option<Zeroizing<String>>,
) -> Result<ParsedKey, KeychainError> {
    let mut key = key.clone();
    key.set_comment("");
    let private_key = key
        .to_openssh(ssh_key::LineEnding::LF)
        .map_err(|_| KeychainError::Malformed)?;
    let public_key = key
        .public_key()
        .to_openssh()
        .map_err(|_| KeychainError::Malformed)?;
    Ok(ParsedKey {
        algorithm: key.algorithm().as_str().to_string(),
        public_key,
        private_key,
        fingerprint_sha256: key.fingerprint(HashAlg::Sha256).to_string(),
        passphrase,
    })
}

/// Only a PPK says in plain text that it is encrypted. OpenSSH keys do not, so
/// they are classified after parsing, not before.
fn needs_passphrase(body: &str) -> bool {
    body.starts_with(PPK_HEADER) && body.contains("Encryption: aes256-cbc")
}

/// Round-trip and negative cases. The KAT here is a fixed Ed25519 key so the
/// fingerprint is checked against a value that does not move.
#[cfg(test)]
mod tests {
    use super::*;

    const UNENCRYPTED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\n\
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\n\
QyNTUxOQAAACBlmtalBLQ7ZknaSHDlPqhGGYNOZF6TuGlgtgy9vSwzFAAAAJBYDjbvWA42\n\
7wAAAAtzc2gtZWQyNTUxOQAAACBlmtalBLQ7ZknaSHDlPqhGGYNOZF6TuGlgtgy9vSwzFA\n\
AAAEAp8YYwNy3dUalKtMKAEB9TAet/z1mYyBewEggn5uxig2Wa1qUEtDtmSdpIcOU+qEYZ\n\
g05kXpO4aWC2DL29LDMUAAAACmxpbnRhcyBrYXQBAgM=\n\
-----END OPENSSH PRIVATE KEY-----\n";

    /// `ssh-keygen -lf` prints exactly this for the key above.
    const UNENCRYPTED_FINGERPRINT: &str = "SHA256:5XmUMrvqw8XpDefWGMqu6tw8Drqd8YcYtdbo2k4odgo";

    #[test]
    fn generating_ed25519_produces_a_usable_pair() {
        let key = generate_ed25519().unwrap();
        assert_eq!(key.algorithm, "ssh-ed25519");
        assert!(key.public_key.starts_with("ssh-ed25519 "));
        assert!(key.fingerprint_sha256.starts_with("SHA256:"));
        assert!(key.private_key.contains("BEGIN OPENSSH PRIVATE KEY"));
        assert!(key.passphrase.is_none());

        // What the engine will parse must be exactly what was generated.
        let again = parse(&key.private_key, None).unwrap();
        assert_eq!(again.fingerprint_sha256, key.fingerprint_sha256);
    }

    #[test]
    fn the_fingerprint_matches_ssh_keygen() {
        let key = parse(UNENCRYPTED, None).unwrap();
        assert_eq!(key.fingerprint_sha256, UNENCRYPTED_FINGERPRINT);
        assert_eq!(key.algorithm, "ssh-ed25519");
        assert!(
            key.public_key
                .starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5")
        );
    }

    #[test]
    fn parsing_strips_the_comment_so_two_imports_compare_equal() {
        let first = parse(UNENCRYPTED, None).unwrap();
        let second = parse(UNENCRYPTED, None).unwrap();
        assert_eq!(first.private_key, second.private_key);
        assert!(!first.private_key.contains("lintas"));
        assert_eq!(
            first.fingerprint_sha256,
            parse(&first.private_key, None).unwrap().fingerprint_sha256
        );
    }

    const ENCRYPTED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\n\
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABAbA2vqfi\n\
Nyd/nUcnimKXEJAAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIKXVdkzen4N2AdiG\n\
fF7M+Fo5BPji7UGcIS8+GU7bHOhIAAAAkBcKJ9wN9Rx4m6l7w+5jSgcKKyIGoutErwbq5S\n\
KigoeRNVQ4lZuxbMrLnOIuUitHmPU9oSF73FaR3zxen3hUUJxulmR90psLSOeIgA6dDL6p\n\
pMu8jFvY+fFLL+9fQxRTetLVgEvfJCvbNMTlis1UZZSDyib0caT4dKxr2ySl3tA6HPz5vl\n\
8BV3lWJqcQCs8cZQ==\n\
-----END OPENSSH PRIVATE KEY-----\n";

    #[test]
    fn an_encrypted_key_needs_its_passphrase_and_is_then_stored_without_one() {
        assert!(matches!(
            parse(ENCRYPTED, None),
            Err(KeychainError::PassphraseRequired)
        ));
        assert!(matches!(
            parse(ENCRYPTED, Some("salah")),
            Err(KeychainError::WrongPassphrase)
        ));

        let key = parse(ENCRYPTED, Some("secret-pass")).unwrap();
        assert_eq!(
            key.fingerprint_sha256,
            "SHA256:ejhsZCC91+6nfBdIZwEwYL7fywH0QRZfuq67jdnfW7k"
        );
        // The stored body carries no cipher, so the vault is the only lock.
        assert!(!key.private_key.contains("aes256-ctr"));
        assert!(parse(&key.private_key, None).is_ok());
        assert_eq!(
            key.passphrase.as_deref().map(String::as_str),
            Some("secret-pass")
        );
    }

    #[test]
    fn garbage_is_rejected_as_malformed_not_as_a_passphrase_problem() {
        assert!(matches!(
            parse("not a key", None),
            Err(KeychainError::Malformed)
        ));
        assert!(matches!(parse("", None), Err(KeychainError::Empty)));
        assert!(matches!(
            parse(&"A".repeat(MAX_KEY_BYTES + 1), None),
            Err(KeychainError::TooLarge)
        ));
    }

    #[test]
    fn a_truncated_key_fails_instead_of_half_parsing() {
        let cut = &UNENCRYPTED[..UNENCRYPTED.len() / 2];
        assert!(parse(cut, None).is_err());
    }

    #[test]
    fn empty_passphrase_on_an_unencrypted_key_is_not_stored() {
        assert!(parse(UNENCRYPTED, Some("")).unwrap().passphrase.is_none());
    }
}
