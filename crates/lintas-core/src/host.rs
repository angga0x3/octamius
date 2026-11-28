use serde::{Deserialize, Serialize};

use crate::id::{GroupId, HostId, IdentityId, KeyId, SnippetId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    Password,
    Key,
    Agent,
    KeyboardInteractive,
    /// Ask on connect, never touch the vault. Used by the quick-connect flow.
    Prompt,
}

/// Per-host overrides. Stored as JSON, so the shape must stay backward
/// compatible: add fields with `#[serde(default)]` and never rename.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostOptions {
    pub keepalive_interval_secs: Option<u32>,
    /// Empty means "engine default" (modern algorithms only).
    pub kex: Vec<String>,
    pub ciphers: Vec<String>,
    pub host_key_algorithms: Vec<String>,
    pub env: Vec<(String, String)>,
    pub startup_snippet: Option<SnippetId>,
    pub terminal_theme: Option<String>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Host {
    pub id: HostId,
    pub group_id: Option<GroupId>,
    pub label: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub auth_method: AuthMethod,
    /// Shared credentials. Resolution order, first hit wins:
    /// host field, then identity, then nearest group default, then prompt.
    pub identity_id: Option<IdentityId>,
    pub key_id: Option<KeyId>,
    pub jump_hosts: Vec<HostId>,
    pub tags: Vec<String>,
    pub options: HostOptions,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_connected_at: Option<i64>,
}

impl Host {
    pub fn new(label: impl Into<String>, hostname: impl Into<String>) -> Self {
        let now = now_millis();
        Self {
            id: HostId::new(),
            group_id: None,
            label: label.into(),
            hostname: hostname.into(),
            port: 22,
            username: None,
            auth_method: AuthMethod::Prompt,
            identity_id: None,
            key_id: None,
            jump_hosts: Vec::new(),
            tags: Vec::new(),
            options: HostOptions::default(),
            created_at: now,
            updated_at: now,
            last_connected_at: None,
        }
    }

    /// Rejects jump chains that reference the host itself. Multi-hop cycles are
    /// checked in the store, where the full graph is available.
    pub fn validate(&self) -> Result<(), crate::CoreError> {
        if self.label.trim().is_empty() {
            return Err(crate::CoreError::Invalid("host label must not be empty"));
        }
        if self.hostname.trim().is_empty() {
            return Err(crate::CoreError::Invalid("hostname must not be empty"));
        }
        if self.hostname.contains(' ') && !self.hostname.contains(':') {
            // Spaces are legal inside IPv6 literals, never inside a bare name.
            return Err(crate::CoreError::Invalid(
                "hostname must not contain spaces",
            ));
        }
        if self.port == 0 {
            return Err(crate::CoreError::Invalid(
                "port must be between 1 and 65535",
            ));
        }
        if self.jump_hosts.contains(&self.id) {
            return Err(crate::CoreError::Invalid("host cannot jump through itself"));
        }
        if self.auth_method == AuthMethod::Key
            && self.key_id.is_none()
            && self.identity_id.is_none()
        {
            return Err(crate::CoreError::Invalid(
                "key auth requires a key_id or an identity that supplies one",
            ));
        }
        Ok(())
    }
}

pub fn now_millis() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Parses `user@host:port` the way the quick-connect box does.
pub fn parse_target(input: &str) -> Result<(Option<String>, String, u16), crate::CoreError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(crate::CoreError::Invalid("empty target"));
    }
    let (user, rest) = match trimmed.rsplit_once('@') {
        Some((user, rest)) => (Some(user.to_string()), rest),
        None => (None, trimmed),
    };
    if rest.is_empty() {
        return Err(crate::CoreError::Invalid("missing hostname"));
    }
    // Bare IPv6 without brackets: `::1` is a valid host, not host:port.
    if rest.matches(':').count() > 1 && !rest.starts_with('[') {
        return Ok((user, rest.to_string(), 22));
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port
                .parse()
                .map_err(|_| crate::CoreError::Invalid("port is not a number"))?;
            (host, port)
        }
        None => (rest, 22),
    };
    if host.is_empty() {
        return Err(crate::CoreError::Invalid("missing hostname"));
    }
    Ok((user, host.trim_matches(['[', ']']).to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quick_connect_targets() {
        assert_eq!(
            parse_target("kartika@10.0.0.5:2222").unwrap(),
            (Some("kartika".into()), "10.0.0.5".into(), 2222)
        );
        assert_eq!(
            parse_target("db.internal").unwrap(),
            (None, "db.internal".into(), 22)
        );
        assert_eq!(parse_target("[::1]:2200").unwrap().1, "::1");
        assert_eq!(parse_target("fe80::1").unwrap().2, 22);
        assert!(parse_target("user@").is_err());
        assert!(parse_target("host:99999").is_err());
    }

    #[test]
    fn rejects_host_without_label_or_hostname() {
        let mut host = Host::new("web-01", "web-01.example.com");
        assert!(host.validate().is_ok());
        host.label = "  ".into();
        assert!(host.validate().is_err());
    }

    #[test]
    fn key_auth_requires_a_key_source() {
        let mut host = Host::new("web-01", "web-01.example.com");
        host.auth_method = AuthMethod::Key;
        assert!(host.validate().is_err());
        host.key_id = Some(KeyId::new());
        assert!(host.validate().is_ok());
    }
}
