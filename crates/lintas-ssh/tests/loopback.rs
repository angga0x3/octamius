//! Integration tests against a real OpenSSH server.
//!
//! Skipped unless the fixture environment is present:
//!
//! ```text
//! LINTAS_TEST_SSH_PORT=2222
//! LINTAS_TEST_SSH_KEY=/path/to/client_ed25519
//! LINTAS_TEST_SSH_USER=lintastest
//! LINTAS_TEST_SSH_JUMP_PORT=2223   (optional, for the chain test)
//! LINTAS_TEST_SSH_HOST=127.0.0.1   (default)
//! ```
//!
//! The point of running against real sshd is that russh's own tests cannot catch
//! a misunderstanding of OpenSSH behaviour, which is most of what goes wrong with
//! an SSH client.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use lintas_ssh::{
    AuthMaterial, ConnectRequest, Endpoint, Engine, EngineConfig, Hop, HostKeyFingerprint,
    KnownHostVerdict, KnownHostVerifier, Session, SshError, TerminalSize, UnknownHostPolicy,
};
use zeroize::Zeroizing;

struct Fixture {
    host: String,
    port: u16,
    jump_port: Option<u16>,
    user: String,
    private_key: Zeroizing<String>,
}

fn fixture() -> Option<Fixture> {
    let port = std::env::var("LINTAS_TEST_SSH_PORT").ok()?.parse().ok()?;
    let key_path = std::env::var("LINTAS_TEST_SSH_KEY").ok()?;
    let private_key = std::fs::read_to_string(&key_path).ok()?;
    Some(Fixture {
        host: std::env::var("LINTAS_TEST_SSH_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
        port,
        jump_port: std::env::var("LINTAS_TEST_SSH_JUMP_PORT")
            .ok()
            .and_then(|p| p.parse().ok()),
        user: std::env::var("LINTAS_TEST_SSH_USER").unwrap_or_else(|_| "lintastest".into()),
        private_key: Zeroizing::new(private_key),
    })
}

macro_rules! fixture_or_skip {
    () => {
        match fixture() {
            Some(fixture) => fixture,
            None => {
                eprintln!("skipping: set LINTAS_TEST_SSH_PORT and LINTAS_TEST_SSH_KEY");
                return;
            }
        }
    };
}

/// Behaves like the real known_hosts store: unknown first, then match, then
/// changed when the fingerprint moves.
#[derive(Default)]
struct MemoryVerifier {
    entries: Mutex<HashMap<(String, u16, String), String>>,
}

impl MemoryVerifier {
    fn entries(&self) -> usize {
        self.entries.lock().unwrap().len()
    }
}

#[async_trait]
impl KnownHostVerifier for MemoryVerifier {
    async fn check(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<KnownHostVerdict, SshError> {
        let key = (host.to_string(), port, presented.key_type.clone());
        let stored = self.entries.lock().unwrap().get(&key).cloned();
        Ok(match stored {
            None => KnownHostVerdict::Unknown {
                presented: presented.clone(),
            },
            Some(sha) if sha == presented.sha256 => KnownHostVerdict::Match,
            Some(sha) => KnownHostVerdict::Changed {
                presented: presented.clone(),
                stored: HostKeyFingerprint {
                    key_type: presented.key_type.clone(),
                    sha256: sha,
                    public_key: String::new(),
                },
            },
        })
    }

    async fn accept(
        &self,
        host: &str,
        port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<(), SshError> {
        self.entries.lock().unwrap().insert(
            (host.to_string(), port, presented.key_type.clone()),
            presented.sha256.clone(),
        );
        Ok(())
    }
}

/// Always reports the key as changed, to exercise the interception path.
struct ChangedVerifier;

#[async_trait]
impl KnownHostVerifier for ChangedVerifier {
    async fn check(
        &self,
        _host: &str,
        _port: u16,
        presented: &HostKeyFingerprint,
    ) -> Result<KnownHostVerdict, SshError> {
        Ok(KnownHostVerdict::Changed {
            presented: presented.clone(),
            stored: HostKeyFingerprint {
                key_type: presented.key_type.clone(),
                sha256: "SHA256:stored-key-on-record".into(),
                public_key: String::new(),
            },
        })
    }

    async fn accept(
        &self,
        _host: &str,
        _port: u16,
        _presented: &HostKeyFingerprint,
    ) -> Result<(), SshError> {
        Ok(())
    }
}

fn hop(fixture: &Fixture, port: u16) -> Hop {
    Hop {
        endpoint: Endpoint {
            hostname: fixture.host.clone(),
            port,
            username: fixture.user.clone(),
        },
        auth: AuthMaterial::Key {
            private_key: fixture.private_key.clone(),
        },
    }
}

fn single(fixture: &Fixture) -> ConnectRequest {
    ConnectRequest {
        hops: vec![hop(fixture, fixture.port)],
        terminal: TerminalSize {
            cols: 100,
            rows: 30,
        },
    }
}

fn engine(verifier: Arc<dyn KnownHostVerifier>, policy: UnknownHostPolicy) -> Engine {
    Engine::new(
        verifier,
        EngineConfig {
            unknown_host_policy: policy,
            ..EngineConfig::default()
        },
    )
}

async fn read_until(session: &mut Session, needle: &str, budget: Duration) -> String {
    let deadline = Instant::now() + budget;
    let mut collected = String::new();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remaining, session.recv()).await {
            Ok(Some(chunk)) => {
                collected.push_str(&String::from_utf8_lossy(&chunk));
                if collected.contains(needle) {
                    return collected;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    panic!("did not see {needle:?} within the budget, got: {collected:?}");
}

#[tokio::test]
async fn unknown_host_key_is_refused_with_the_fingerprint() {
    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::Reject,
    );

    let error = engine
        .connect(single(&fixture))
        .await
        .err()
        .expect("an unknown host key must abort the connection");
    match error {
        SshError::HostKeyUnknown { presented, address } => {
            assert_eq!(address.port, fixture.port);
            assert_eq!(presented.key_type, "ssh-ed25519");
            assert!(
                presented.sha256.starts_with("SHA256:"),
                "got {}",
                presented.sha256
            );
        }
        other => panic!("expected HostKeyUnknown, got {other:?}"),
    }
}

#[tokio::test]
async fn trust_on_first_use_records_the_key_and_matches_next_time() {
    let fixture = fixture_or_skip!();
    let memory = Arc::new(MemoryVerifier::default());
    let verifier: Arc<dyn KnownHostVerifier> = memory.clone();

    let connection = engine(Arc::clone(&verifier), UnknownHostPolicy::TrustOnFirstUse)
        .connect(single(&fixture))
        .await
        .expect("first connection should be trusted");
    connection.close().await;
    assert_eq!(memory.entries(), 1);

    // Second connection with the strict policy: the stored key must match.
    engine(verifier, UnknownHostPolicy::Reject)
        .connect(single(&fixture))
        .await
        .expect("second connection should match the recorded key");
}

#[tokio::test]
async fn a_changed_host_key_is_refused() {
    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(ChangedVerifier),
        UnknownHostPolicy::TrustOnFirstUse,
    );

    let error = engine
        .connect(single(&fixture))
        .await
        .err()
        .expect("a changed host key must abort the connection");
    match error {
        SshError::HostKeyChanged {
            presented,
            stored,
            address,
        } => {
            assert_eq!(address.port, fixture.port);
            assert_eq!(stored.sha256, "SHA256:stored-key-on-record");
            assert!(presented.sha256.starts_with("SHA256:"));
        }
        other => panic!("expected HostKeyChanged, got {other:?}"),
    }
}

#[tokio::test]
async fn a_pty_session_runs_a_command() {
    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::TrustOnFirstUse,
    );
    let connection = engine.connect(single(&fixture)).await.unwrap();
    let mut session = connection.open_shell(None).await.unwrap();

    session.write(b"printf 'MARK-%s\\n' 4242\r").await.unwrap();
    let output = read_until(&mut session, "MARK-4242", Duration::from_secs(10)).await;
    assert!(output.contains("MARK-4242"));

    // Resize must not break the session.
    session
        .resize(TerminalSize {
            cols: 132,
            rows: 43,
        })
        .await
        .unwrap();
    session
        .write(b"printf 'AFTER-%s\\n' resize\r")
        .await
        .unwrap();
    read_until(&mut session, "AFTER-resize", Duration::from_secs(10)).await;

    session.close().await;
    connection.close().await;
}

#[tokio::test]
async fn a_jump_chain_reaches_the_second_server() {
    let fixture = fixture_or_skip!();
    let Some(jump_port) = fixture.jump_port else {
        eprintln!("skipping: LINTAS_TEST_SSH_JUMP_PORT is not set");
        return;
    };

    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::TrustOnFirstUse,
    );
    let request = ConnectRequest {
        hops: vec![hop(&fixture, jump_port), hop(&fixture, fixture.port)],
        terminal: TerminalSize::default(),
    };

    let connection = engine.connect(request).await.expect("chain should connect");
    let mut session = connection.open_shell(None).await.unwrap();
    session.write(b"printf 'JUMP-%s\\n' ok\r").await.unwrap();
    let output = read_until(&mut session, "JUMP-ok", Duration::from_secs(10)).await;
    assert!(output.contains("JUMP-ok"));
    session.close().await;
    connection.close().await;
}

#[tokio::test]
async fn bulk_output_is_batched_and_fast_enough() {
    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::TrustOnFirstUse,
    );
    let connection = engine.connect(single(&fixture)).await.unwrap();
    let mut session = connection.open_shell(None).await.unwrap();

    // Roughly 1.4 MB of shell output through a pty.
    let started = Instant::now();
    session
        .write(b"seq 1 200000 | tail -200000\r")
        .await
        .unwrap();

    let mut bytes = 0usize;
    let mut chunks = 0usize;
    let mut largest = 0usize;
    let budget = Duration::from_secs(20);
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remaining, session.recv()).await {
            Ok(Some(chunk)) => {
                bytes += chunk.len();
                chunks += 1;
                largest = largest.max(chunk.len());
                if bytes > 1_000_000 {
                    break;
                }
            }
            _ => break,
        }
    }
    let elapsed = started.elapsed();

    assert!(bytes > 1_000_000, "only received {bytes} bytes");
    let throughput = bytes as f64 / elapsed.as_secs_f64();
    eprintln!(
        "throughput: {:.1} MB/s, {chunks} chunks, largest {} bytes",
        throughput / 1_000_000.0,
        largest
    );
    // Coalescing must actually coalesce: 1 MB in one-packet chunks would be
    // thousands of messages.
    assert!(
        chunks < bytes / 512,
        "{chunks} chunks for {bytes} bytes is not batched"
    );
    assert!(
        largest <= 64 * 1024,
        "chunk of {largest} bytes is too large"
    );

    session.close().await;
    connection.close().await;
}

/// A local TCP listener whose connections ride the SSH session. The echo server
/// stands in for a database that only the server can reach.
#[tokio::test]
async fn a_local_forward_carries_bytes_through_the_session() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::TrustOnFirstUse,
    );
    let connection = engine.connect(single(&fixture)).await.expect("connect");
    let (opener, driver) = lintas_ssh::split_connection(connection);
    let driver = tokio::spawn(driver);

    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = echo.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = echo.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = [0u8; 64];
                if let Ok(read) = socket.read(&mut buffer).await {
                    let _ = socket.write_all(&buffer[..read]).await;
                }
            });
        }
    });

    let forward = lintas_ssh::start_local_forward(
        opener,
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1",
        echo_addr.port(),
    )
    .await
    .expect("listener");

    let mut client = tokio::net::TcpStream::connect(forward.bind).await.unwrap();
    client.write_all(b"tunnel-ping").await.unwrap();
    let mut buffer = [0u8; 32];
    let read = tokio::time::timeout(Duration::from_secs(10), client.read(&mut buffer))
        .await
        .expect("the tunnel must answer within ten seconds")
        .unwrap();
    assert_eq!(&buffer[..read], b"tunnel-ping");
    assert_eq!(forward.accepted(), 1);

    forward.stop();
    driver.abort();
}

/// SOCKS5 CONNECT through the session, spoken by hand so the test asserts the
/// wire format and not just "some bytes came back".
#[tokio::test]
async fn a_socks_connect_reaches_a_server_only_the_session_can_see() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let fixture = fixture_or_skip!();
    let engine = engine(
        Arc::new(MemoryVerifier::default()),
        UnknownHostPolicy::TrustOnFirstUse,
    );
    let connection = engine.connect(single(&fixture)).await.expect("connect");
    let (opener, driver) = lintas_ssh::split_connection(connection);
    let driver = tokio::spawn(driver);

    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = echo.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = echo.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buffer = [0u8; 64];
                if let Ok(read) = socket.read(&mut buffer).await {
                    let _ = socket.write_all(&buffer[..read]).await;
                }
            });
        }
    });

    let forward = lintas_ssh::start_socks_forward(opener, "127.0.0.1:0".parse().unwrap())
        .await
        .expect("socks listener");

    let mut client = tokio::net::TcpStream::connect(forward.bind).await.unwrap();
    // greeting: SOCKS5, one method, "no authentication"
    client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut method = [0u8; 2];
    client.read_exact(&mut method).await.unwrap();
    assert_eq!(method, [0x05, 0x00]);

    // CONNECT 127.0.0.1:echo_port
    let mut request = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
    request.extend_from_slice(&echo_addr.port().to_be_bytes());
    client.write_all(&request).await.unwrap();

    let mut reply = [0u8; 10];
    client.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[0], 0x05, "SOCKS version");
    assert_eq!(reply[1], 0x00, "CONNECT must succeed: {reply:?}");

    client.write_all(b"socks-ping").await.unwrap();
    let mut buffer = [0u8; 32];
    let read = tokio::time::timeout(Duration::from_secs(10), client.read(&mut buffer))
        .await
        .expect("the proxied connection must answer")
        .unwrap();
    assert_eq!(&buffer[..read], b"socks-ping");

    assert_eq!(forward.accepted(), 1);
    forward.stop();
    driver.abort();
}

/// A real ssh-agent holding the fixture key. The endpoint override exists for
/// this and for people whose agent listens somewhere unusual.
#[cfg(unix)]
mod agent {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Child, Command};

    struct Agent {
        child: Child,
        socket: std::path::PathBuf,
        dir: std::path::PathBuf,
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn start() -> Option<Agent> {
        let dir = std::env::temp_dir().join(format!(
            "lintas-agent-{}",
            std::process::id() as u64 * 1000 + rand_suffix()
        ));
        std::fs::create_dir_all(&dir).ok()?;
        let socket = dir.join("agent.sock");
        let child = Command::new("ssh-agent")
            .arg("-a")
            .arg(&socket)
            .arg("-D")
            .env_remove("SSH_AUTH_SOCK")
            .spawn()
            .ok()?;

        // The socket appears a moment after the process starts.
        for _ in 0..100 {
            if socket.exists() {
                return Some(Agent { child, socket, dir });
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    fn rand_suffix() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 % 1_000_000)
            .unwrap_or(0)
    }

    fn add_identity(agent: &Agent, key_path: &str) -> bool {
        // ssh-add refuses a key that anyone else can read, and the fixture key is
        // intentionally world-readable so the test process can read it.
        let copy = agent.dir.join("id_ed25519");
        if std::fs::copy(key_path, &copy).is_err() {
            return false;
        }
        let _ = std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o600));
        Command::new("ssh-add")
            .arg(&copy)
            .env("SSH_AUTH_SOCK", &agent.socket)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn agent_engine(socket: &std::path::Path) -> Engine {
        Engine::new(
            Arc::new(MemoryVerifier::default()),
            EngineConfig {
                unknown_host_policy: UnknownHostPolicy::TrustOnFirstUse,
                agent_endpoint: Some(socket.to_path_buf()),
                ..EngineConfig::default()
            },
        )
    }

    fn agent_request(fixture: &Fixture) -> ConnectRequest {
        ConnectRequest {
            hops: vec![Hop {
                endpoint: Endpoint {
                    hostname: fixture.host.clone(),
                    port: fixture.port,
                    username: fixture.user.clone(),
                },
                auth: AuthMaterial::Agent,
            }],
            terminal: TerminalSize { cols: 80, rows: 24 },
        }
    }

    #[tokio::test]
    async fn a_key_held_by_the_agent_authenticates_without_touching_the_file() {
        let fixture = fixture_or_skip!();
        let Some(agent) = start() else {
            eprintln!("skipping: ssh-agent is not available");
            return;
        };
        let key_path = std::env::var("LINTAS_TEST_SSH_KEY").unwrap();
        if !add_identity(&agent, &key_path) {
            eprintln!("skipping: ssh-add refused the fixture key");
            return;
        }

        let connection = agent_engine(&agent.socket)
            .connect(agent_request(&fixture))
            .await
            .expect("agent auth should connect");

        let mut session = connection.open_shell(None).await.unwrap();
        session
            .write(b"printf 'agent-marker-%s\\n' 9\r")
            .await
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut collected = String::new();
        while Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), session.recv()).await {
                Ok(Some(chunk)) => {
                    collected.push_str(&String::from_utf8_lossy(&chunk));
                    if collected.contains("agent-marker-9") {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        assert!(
            collected.contains("agent-marker-9"),
            "shell never echoed the marker: {collected:?}"
        );
        session.close().await;
    }

    #[tokio::test]
    async fn an_empty_agent_says_what_to_do_instead_of_failing_silently() {
        let fixture = fixture_or_skip!();
        let Some(agent) = start() else {
            eprintln!("skipping: ssh-agent is not available");
            return;
        };

        let error = agent_engine(&agent.socket)
            .connect(agent_request(&fixture))
            .await
            .err()
            .expect("an agent with no identities must fail");
        assert!(
            format!("{error}").contains("ssh-add"),
            "the message must name the fix: {error}"
        );
    }
}
