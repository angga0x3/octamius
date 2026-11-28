use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

/// A heap string that wipes itself on drop and refuses to be printed.
///
/// `Display` is deliberately not implemented: the fastest way to leak a
/// password is a `format!` in a log line, so make that fail to compile.
#[derive(Clone, Default, Zeroize, ZeroizeOnDrop)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Explicit, greppable access. Every call site is an audit point.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(<redacted>)")
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_does_not_leak_the_value() {
        let secret = SecretString::new("hunter2");
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "SecretString(<redacted>)");
        assert!(!rendered.contains("hunter2"));
    }

    #[test]
    fn expose_returns_the_value() {
        let secret = SecretString::new("hunter2");
        assert_eq!(secret.expose(), "hunter2");
        assert!(!secret.is_empty());
    }
}
