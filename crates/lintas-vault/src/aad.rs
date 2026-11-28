use crate::error::VaultError;

const AAD_PREFIX: &[u8] = b"lintas.aad.v1";
const MAX_COMPONENT_LEN: usize = 64;

/// Associated data for one encrypted cell.
///
/// Canonical form: `"lintas.aad.v1" \0 table \0 column \0 row`, NUL separated so
/// no combination of components can collide with another. Because the row id is
/// part of it, copying a ciphertext from `hosts.password_enc` of row A into row
/// B, or into `identities.password_enc`, fails authentication instead of
/// decrypting someone else's secret into the wrong place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldAad<'a> {
    pub table: &'a str,
    pub column: &'a str,
    pub row: &'a str,
}

impl<'a> FieldAad<'a> {
    pub fn new(table: &'a str, column: &'a str, row: &'a str) -> Self {
        Self { table, column, row }
    }

    pub fn encode(&self) -> Result<Vec<u8>, VaultError> {
        let mut out = Vec::with_capacity(AAD_PREFIX.len() + 3 * MAX_COMPONENT_LEN);
        out.extend_from_slice(AAD_PREFIX);
        for component in [self.table, self.column, self.row] {
            validate_component(component)?;
            out.push(0);
            out.extend_from_slice(component.as_bytes());
        }
        Ok(out)
    }
}

fn validate_component(component: &str) -> Result<(), VaultError> {
    if component.is_empty() {
        return Err(VaultError::InvalidAad("component is empty"));
    }
    if component.len() > MAX_COMPONENT_LEN {
        return Err(VaultError::InvalidAad("component is too long"));
    }
    if component.as_bytes().contains(&0) {
        return Err(VaultError::InvalidAad("component contains NUL"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_unambiguous() {
        let a = FieldAad::new("hosts", "password_enc", "abc:def")
            .encode()
            .unwrap();
        let b = FieldAad::new("hosts", "password_enc:abc", "def")
            .encode()
            .unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn encoding_is_stable() {
        let aad = FieldAad::new("hosts", "password_enc", "row-1");
        assert_eq!(aad.encode().unwrap(), aad.encode().unwrap());
        assert_eq!(
            aad.encode().unwrap(),
            b"lintas.aad.v1\x00hosts\x00password_enc\x00row-1"
        );
    }

    #[test]
    fn rejects_ambiguous_components() {
        assert!(FieldAad::new("", "c", "r").encode().is_err());
        assert!(FieldAad::new("t\0x", "c", "r").encode().is_err());
        assert!(
            FieldAad::new("t", &"c".repeat(MAX_COMPONENT_LEN + 1), "r")
                .encode()
                .is_err()
        );
    }
}
