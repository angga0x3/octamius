use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::id::HostId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForwardKind {
    Local,
    Remote,
    Dynamic,
}

impl ForwardKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Dynamic => "dynamic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "local" => Some(Self::Local),
            "remote" => Some(Self::Remote),
            "dynamic" => Some(Self::Dynamic),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortForward {
    pub id: Uuid,
    pub host_id: HostId,
    pub kind: ForwardKind,
    pub bind_addr: String,
    pub bind_port: u16,
    /// Unused for dynamic forwards, where the destination is chosen per connection.
    pub dest_addr: Option<String>,
    pub dest_port: Option<u16>,
    pub auto_start: bool,
}

impl PortForward {
    /// Binding anything other than loopback deserves a confirmation dialog in
    /// the UI; the check lives here so the backend and the warning agree.
    pub fn is_publicly_bound(&self) -> bool {
        !matches!(self.bind_addr.as_str(), "127.0.0.1" | "::1" | "localhost")
    }

    pub fn validate(&self) -> Result<(), crate::CoreError> {
        if self.bind_port == 0 {
            return Err(crate::CoreError::Invalid("bind port must not be zero"));
        }
        if !matches!(self.kind, ForwardKind::Dynamic) {
            let dest_addr = self
                .dest_addr
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or(crate::CoreError::Invalid("destination address is required"))?;
            if dest_addr.contains(char::is_whitespace) {
                return Err(crate::CoreError::Invalid(
                    "destination address contains whitespace",
                ));
            }
            if self.dest_port.unwrap_or(0) == 0 {
                return Err(crate::CoreError::Invalid("destination port is required"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forward(kind: ForwardKind) -> PortForward {
        PortForward {
            id: Uuid::now_v7(),
            host_id: HostId::new(),
            kind,
            bind_addr: "127.0.0.1".into(),
            bind_port: 8080,
            dest_addr: Some("db".into()),
            dest_port: Some(5432),
            auto_start: false,
        }
    }

    #[test]
    fn loopback_bind_is_not_public() {
        assert!(!forward(ForwardKind::Local).is_publicly_bound());
    }

    #[test]
    fn wildcard_bind_is_public() {
        let mut f = forward(ForwardKind::Local);
        f.bind_addr = "0.0.0.0".into();
        assert!(f.is_publicly_bound());
        assert!(f.validate().is_ok());
    }

    #[test]
    fn dynamic_forwards_do_not_need_a_destination() {
        let mut f = forward(ForwardKind::Dynamic);
        f.dest_addr = None;
        f.dest_port = None;
        assert!(f.validate().is_ok());
    }

    #[test]
    fn local_forwards_need_a_destination_port() {
        let mut f = forward(ForwardKind::Local);
        f.dest_port = None;
        assert!(f.validate().is_err());
    }
}
