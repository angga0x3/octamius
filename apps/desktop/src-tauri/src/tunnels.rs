//! Local port forwards bound to a live session.
//!
//! The transport lives in `lintas-ssh::forward`; this module owns the registry
//! and the policy. Policy first: a forward that listens on anything other than
//! loopback is a proxy for the whole LAN, so this milestone refuses it outright
//! instead of warning in a toast that nobody reads.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;

use lintas_ssh::{LocalForward, Opener, SocksForward, start_local_forward, start_socks_forward};
use serde::Serialize;
use uuid::Uuid;

use crate::commands::CommandError;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TunnelDto {
    pub id: String,
    pub session_id: String,
    /// `local` or `dynamic`. The UI labels and the form fields follow this.
    pub kind: String,
    /// The address the listener actually bound, so a `0` port comes back filled.
    pub bind_address: String,
    /// Absent for a SOCKS tunnel, where the client names the target per connection.
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
    pub accepted: u64,
}

enum Forward {
    Local(LocalForward),
    Dynamic(SocksForward),
}

impl Forward {
    fn bind(&self) -> std::net::SocketAddr {
        match self {
            Self::Local(forward) => forward.bind,
            Self::Dynamic(forward) => forward.bind,
        }
    }

    fn accepted(&self) -> u64 {
        match self {
            Self::Local(forward) => forward.accepted(),
            Self::Dynamic(forward) => forward.accepted(),
        }
    }

    fn stop(self) {
        match self {
            Self::Local(forward) => forward.stop(),
            Self::Dynamic(forward) => forward.stop(),
        }
    }
}

struct Entry {
    session_id: String,
    kind: &'static str,
    target: Option<(String, u16)>,
    forward: Forward,
}

#[derive(Default)]
pub struct Tunnels {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Tunnels {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loopback only, for now. `PortForward::is_publicly_bound` already defines
    /// what a public bind means; the confirmation flow that should precede it
    /// does not exist yet.
    pub fn check_bind(host: &str) -> Result<(), CommandError> {
        let parsed: IpAddr = host
            .parse()
            .map_err(|_| CommandError::new("bad_input", "alamat bind tidak valid"))?;
        if parsed.is_loopback() {
            Ok(())
        } else {
            Err(CommandError::new(
                "bind_public_unsupported",
                "hanya 127.0.0.1 yang diizinkan; bind ke jaringan butuh konfirmasi tersendiri",
            ))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        &self,
        session_id: &str,
        opener: Opener,
        kind: &str,
        bind_host: &str,
        bind_port: u16,
        target_host: Option<&str>,
        target_port: Option<u16>,
    ) -> Result<TunnelDto, CommandError> {
        Self::check_bind(bind_host)?;
        let bind: SocketAddr = format!("{bind_host}:{bind_port}")
            .parse()
            .map_err(|_| CommandError::new("bad_input", "alamat bind tidak valid"))?;

        let (label, target, forward) = match kind {
            "local" => {
                let host = target_host
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| CommandError::new("bad_input", "host tujuan wajib diisi"))?;
                let port = target_port
                    .filter(|port| *port != 0)
                    .ok_or_else(|| CommandError::new("bad_input", "port tujuan wajib diisi"))?;
                let forward = start_local_forward(opener, bind, host, port)
                    .await
                    .map_err(|error| CommandError::new("tunnel", error.to_string()))?;
                (
                    "local",
                    Some((host.to_string(), port)),
                    Forward::Local(forward),
                )
            }
            "dynamic" => {
                let forward = start_socks_forward(opener, bind)
                    .await
                    .map_err(|error| CommandError::new("tunnel", error.to_string()))?;
                ("dynamic", None, Forward::Dynamic(forward))
            }
            other => {
                return Err(CommandError::new(
                    "bad_input",
                    format!("jenis tunnel tidak dikenal: {other}"),
                ));
            }
        };

        let id = Uuid::now_v7().to_string();
        let dto = TunnelDto {
            id: id.clone(),
            session_id: session_id.to_string(),
            kind: label.to_string(),
            bind_address: forward.bind().to_string(),
            target_host: target.as_ref().map(|(host, _)| host.clone()),
            target_port: target.as_ref().map(|(_, port)| *port),
            accepted: forward.accepted(),
        };

        if let Ok(mut entries) = self.entries.lock() {
            entries.insert(
                id,
                Entry {
                    session_id: session_id.to_string(),
                    kind: label,
                    target,
                    forward,
                },
            );
        }
        Ok(dto)
    }

    pub fn list(&self) -> Vec<TunnelDto> {
        let Ok(entries) = self.entries.lock() else {
            return Vec::new();
        };
        entries
            .iter()
            .map(|(id, entry)| TunnelDto {
                id: id.clone(),
                session_id: entry.session_id.clone(),
                kind: entry.kind.to_string(),
                bind_address: entry.forward.bind().to_string(),
                target_host: entry.target.as_ref().map(|(host, _)| host.clone()),
                target_port: entry.target.as_ref().map(|(_, port)| *port),
                accepted: entry.forward.accepted(),
            })
            .collect()
    }

    pub fn stop(&self, id: &str) -> Result<(), CommandError> {
        let entry = self
            .entries
            .lock()
            .ok()
            .and_then(|mut entries| entries.remove(id))
            .ok_or_else(|| CommandError::new("not_found", "tunnel tidak dikenal"))?;
        entry.forward.stop();
        Ok(())
    }

    /// Called when a session ends. A listener whose opener is gone would accept
    /// connections and drop every one of them, which looks like a hung tunnel.
    pub fn stop_session(&self, session_id: &str) {
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        let doomed: Vec<String> = entries
            .iter()
            .filter(|(_, entry)| entry.session_id == session_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in doomed {
            if let Some(entry) = entries.remove(&id) {
                entry.forward.stop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_the_only_accepted_bind() {
        assert!(Tunnels::check_bind("127.0.0.1").is_ok());
        assert!(Tunnels::check_bind("::1").is_ok());
        assert!(Tunnels::check_bind("0.0.0.0").is_err());
        assert!(Tunnels::check_bind("192.168.1.10").is_err());
        assert!(Tunnels::check_bind("localhost").is_err());
    }

    #[test]
    fn stopping_an_unknown_tunnel_is_a_typed_error() {
        let tunnels = Tunnels::new();
        assert_eq!(tunnels.stop("nope").unwrap_err().code, "not_found");
        assert!(tunnels.list().is_empty());
    }
}
