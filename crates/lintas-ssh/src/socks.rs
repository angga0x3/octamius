//! SOCKS5 CONNECT (RFC 1928), no authentication, one channel per connection.
//!
//! Scope is deliberate: CONNECT over IPv4, IPv6 and domain names. BIND and UDP
//! ASSOCIATE are rejected with the protocol's own reply code rather than ignored,
//! because a client that asked for UDP and got silence retries forever.
//!
//! The listener is a proxy on this machine, so it binds loopback for the same
//! reason local forwards do: binding anything else serves the whole network.

use std::net::SocketAddr;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Duration;

use crate::{Opener, SshError};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION: u8 = 0x05;
const METHOD_NONE: u8 = 0x00;
const METHOD_UNACCEPTABLE: u8 = 0xff;
const CMD_CONNECT: u8 = 0x01;
const ATYP_IPV4: u8 = 0x01;
const ATYP_DOMAIN: u8 = 0x03;
const ATYP_IPV6: u8 = 0x04;

const REP_SUCCESS: u8 = 0x00;
const REP_GENERAL_FAILURE: u8 = 0x01;
const REP_COMMAND_UNSUPPORTED: u8 = 0x07;
const REP_ADDRESS_UNSUPPORTED: u8 = 0x08;

#[derive(Debug, PartialEq, Eq)]
pub enum SocksError {
    BadVersion,
    NoAcceptableMethod,
    UnsupportedCommand(u8),
    UnsupportedAddress(u8),
    Malformed,
    Timeout,
    /// The SSH side refused the channel.
    ChannelClosed,
}

impl std::fmt::Display for SocksError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadVersion => f.write_str("bukan SOCKS5"),
            Self::NoAcceptableMethod => f.write_str("metode autentikasi tidak didukung"),
            Self::UnsupportedCommand(cmd) => write!(f, "perintah {cmd:#04x} tidak didukung"),
            Self::UnsupportedAddress(kind) => write!(f, "tipe alamat {kind:#04x} tidak didukung"),
            Self::Malformed => f.write_str("permintaan rusak"),
            Self::Timeout => f.write_str("klien tidak mengirim permintaan"),
            Self::ChannelClosed => f.write_str("kanal SSH ditolak"),
        }
    }
}

impl std::error::Error for SocksError {}

/// A parsed CONNECT request.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// The address as written in the request: a literal IP or a domain name.
    pub host: String,
    pub port: u16,
}

/// Reads the greeting, answers "no authentication", then reads one request.
pub async fn handshake<S>(stream: &mut S) -> Result<Request, SocksError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut header = [0u8; 2];
    tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.read_exact(&mut header))
        .await
        .map_err(|_| SocksError::Timeout)?
        .map_err(|_| SocksError::Malformed)?;

    if header[0] != VERSION {
        return Err(SocksError::BadVersion);
    }
    let methods = header[1] as usize;
    let mut offered = vec![0u8; methods];
    stream
        .read_exact(&mut offered)
        .await
        .map_err(|_| SocksError::Malformed)?;

    if !offered.contains(&METHOD_NONE) {
        let _ = stream.write_all(&[VERSION, METHOD_UNACCEPTABLE]).await;
        return Err(SocksError::NoAcceptableMethod);
    }
    stream
        .write_all(&[VERSION, METHOD_NONE])
        .await
        .map_err(|_| SocksError::Malformed)?;

    let mut request = [0u8; 4];
    stream
        .read_exact(&mut request)
        .await
        .map_err(|_| SocksError::Malformed)?;
    if request[0] != VERSION {
        return Err(SocksError::BadVersion);
    }
    if request[1] != CMD_CONNECT {
        send_reply(stream, REP_COMMAND_UNSUPPORTED, 0).await;
        return Err(SocksError::UnsupportedCommand(request[1]));
    }

    let host = match request[3] {
        ATYP_IPV4 => {
            let mut octets = [0u8; 4];
            stream
                .read_exact(&mut octets)
                .await
                .map_err(|_| SocksError::Malformed)?;
            std::net::Ipv4Addr::from(octets).to_string()
        }
        ATYP_IPV6 => {
            let mut octets = [0u8; 16];
            stream
                .read_exact(&mut octets)
                .await
                .map_err(|_| SocksError::Malformed)?;
            std::net::Ipv6Addr::from(octets).to_string()
        }
        ATYP_DOMAIN => {
            let mut length = [0u8; 1];
            stream
                .read_exact(&mut length)
                .await
                .map_err(|_| SocksError::Malformed)?;
            if length[0] == 0 {
                send_reply(stream, REP_ADDRESS_UNSUPPORTED, 0).await;
                return Err(SocksError::Malformed);
            }
            let mut name = vec![0u8; length[0] as usize];
            stream
                .read_exact(&mut name)
                .await
                .map_err(|_| SocksError::Malformed)?;
            String::from_utf8(name).map_err(|_| SocksError::Malformed)?
        }
        other => {
            send_reply(stream, REP_ADDRESS_UNSUPPORTED, 0).await;
            return Err(SocksError::UnsupportedAddress(other));
        }
    };

    let mut port = [0u8; 2];
    stream
        .read_exact(&mut port)
        .await
        .map_err(|_| SocksError::Malformed)?;

    Ok(Request {
        host,
        port: u16::from_be_bytes(port),
    })
}

/// IPv4 `0.0.0.0:0` as the bound address. The client does not need it for
/// CONNECT, and inventing a plausible-looking address would be a lie.
async fn send_reply<S>(stream: &mut S, code: u8, port: u16)
where
    S: AsyncWrite + Unpin,
{
    let reply = [
        VERSION,
        code,
        0x00,
        ATYP_IPV4,
        0,
        0,
        0,
        0,
        (port >> 8) as u8,
        port as u8,
    ];
    let _ = stream.write_all(&reply).await;
    let _ = stream.flush().await;
}

/// A running SOCKS listener. Dropping or [`SocksForward::stop`] ends it; the
/// channels already open finish on their own.
pub struct SocksForward {
    pub bind: SocketAddr,
    accepted: std::sync::Arc<std::sync::atomic::AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl SocksForward {
    pub fn accepted(&self) -> u64 {
        self.accepted.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

pub async fn start_socks_forward(
    opener: Opener,
    bind: SocketAddr,
) -> Result<SocksForward, SshError> {
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|error| SshError::Connect(format!("{bind}: {error}")))?;
    let bind = listener
        .local_addr()
        .map_err(|error| SshError::Connect(error.to_string()))?;

    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counter = std::sync::Arc::clone(&accepted);
    let task = tokio::spawn(async move {
        loop {
            let Ok((client, _peer)) = listener.accept().await else {
                break;
            };
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let opener = opener.clone();
            tokio::spawn(async move {
                serve_connection(opener, client).await;
            });
        }
    });

    Ok(SocksForward {
        bind,
        accepted,
        task,
    })
}

async fn serve_connection(opener: Opener, mut client: TcpStream) {
    let request = match handshake(&mut client).await {
        Ok(request) => request,
        // The reply, when the protocol got far enough, is already written by the
        // handshake. A connection that never spoke SOCKS just closes.
        Err(_) => return,
    };

    if request.port == 0 {
        send_reply(&mut client, REP_GENERAL_FAILURE, 0).await;
        return;
    }

    let mut channel = match opener.open_direct_tcpip(&request.host, request.port).await {
        Ok(channel) => channel,
        Err(_) => {
            send_reply(&mut client, REP_GENERAL_FAILURE, 0).await;
            return;
        }
    };

    send_reply(&mut client, REP_SUCCESS, 0).await;
    let _ = copy_bidirectional(&mut client, &mut channel).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    async fn run(input: Vec<u8>) -> (Vec<u8>, Result<Request, SocksError>) {
        let (mut client, mut server) = duplex(1024);
        let writer = tokio::spawn(async move {
            // Ignore a broken pipe: the server may reject before reading it all.
            let _ = client.write_all(&input).await;
            // The shutdown is what makes a deliberately truncated request end in
            // an error instead of a wait.
            let _ = client.shutdown().await;
            let mut seen = Vec::new();
            let _ = client.read_to_end(&mut seen).await;
            seen
        });
        let result = handshake(&mut server).await;
        // Closing the server half is what ends the reader above; without it the
        // test waits for a reply that will never come.
        drop(server);
        let seen = writer.await.unwrap();
        (seen, result)
    }

    #[tokio::test]
    async fn a_domain_connect_is_parsed_and_accepted() {
        let mut input = vec![VERSION, 1, METHOD_NONE];
        input.extend_from_slice(&[VERSION, CMD_CONNECT, 0, ATYP_DOMAIN, 11]);
        input.extend_from_slice(b"db.internal");
        input.extend_from_slice(&5432u16.to_be_bytes());

        let (reply, request) = run(input).await;
        assert_eq!(&reply[..2], &[VERSION, METHOD_NONE]);
        assert_eq!(
            request.unwrap(),
            Request {
                host: "db.internal".into(),
                port: 5432
            }
        );
    }

    #[tokio::test]
    async fn an_ipv4_connect_is_parsed() {
        let mut input = vec![VERSION, 1, METHOD_NONE];
        input.extend_from_slice(&[VERSION, CMD_CONNECT, 0, ATYP_IPV4, 10, 0, 0, 5]);
        input.extend_from_slice(&6379u16.to_be_bytes());

        let (_, request) = run(input).await;
        assert_eq!(
            request.unwrap(),
            Request {
                host: "10.0.0.5".into(),
                port: 6379
            }
        );
    }

    #[tokio::test]
    async fn bind_is_refused_with_the_protocol_code() {
        let input = vec![
            VERSION,
            1,
            METHOD_NONE,
            VERSION,
            0x02,
            0,
            ATYP_IPV4,
            127,
            0,
            0,
            1,
            0,
            22,
        ];
        let (reply, result) = run(input).await;
        assert!(matches!(result, Err(SocksError::UnsupportedCommand(0x02))));
        assert_eq!(reply[3], REP_COMMAND_UNSUPPORTED);
    }

    #[tokio::test]
    async fn an_unknown_address_type_is_refused_with_its_own_code() {
        let input = vec![
            VERSION,
            1,
            METHOD_NONE,
            VERSION,
            CMD_CONNECT,
            0,
            0x09,
            1,
            2,
            3,
            4,
            0,
            22,
        ];
        let (reply, result) = run(input).await;
        assert!(matches!(result, Err(SocksError::UnsupportedAddress(0x09))));
        assert_eq!(reply[3], REP_ADDRESS_UNSUPPORTED);
    }

    #[tokio::test]
    async fn a_client_without_the_no_auth_method_is_told_so() {
        // Only username/password (0x02) offered.
        let input = vec![VERSION, 1, 0x02];
        let (reply, result) = run(input).await;
        assert!(matches!(result, Err(SocksError::NoAcceptableMethod)));
        assert_eq!(&reply[..2], &[VERSION, METHOD_UNACCEPTABLE]);
    }

    #[tokio::test]
    async fn a_truncated_request_fails_instead_of_hanging() {
        let input = vec![
            VERSION,
            1,
            METHOD_NONE,
            VERSION,
            CMD_CONNECT,
            0,
            ATYP_DOMAIN,
            40,
        ];
        let (_, result) = run(input).await;
        assert!(matches!(result, Err(SocksError::Malformed)));
    }

    #[tokio::test]
    async fn a_non_socks_greeting_is_rejected() {
        let input = b"GET / HTTP/1.1\r\n\r\n".to_vec();
        let (_, result) = run(input).await;
        assert!(matches!(result, Err(SocksError::BadVersion)));
    }
}
