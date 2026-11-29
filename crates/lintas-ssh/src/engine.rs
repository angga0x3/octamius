use std::borrow::Cow;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Disconnect, SshId};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::batch::{BatchPolicy, Batcher};
use crate::{
    AuthMaterial, ConnectRequest, HostAddress, HostKeyFingerprint, KnownHostVerdict,
    KnownHostVerifier, SshError,
};

/// A transport that can be a TCP socket or the stream of a `direct-tcpip`
/// channel. Jump chains hand one hop's channel stream to the next hop's client.
trait Transport: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Transport for T {}

/// An owned channel stream, boxed so the concrete russh type stays an
/// implementation detail. SFTP wraps this.
pub trait ByteStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> ByteStream for T {}
pub type BoxedStream = Box<dyn ByteStream>;
type BoxedTransport = Box<dyn Transport>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: u32,
    pub rows: u32,
}

impl Default for TerminalSize {
    fn default() -> Self {
        Self {
            cols: 120,
            rows: 32,
        }
    }
}

impl TerminalSize {
    pub fn clamped(self) -> Self {
        Self {
            cols: self.cols.clamp(1, 1000),
            rows: self.rows.clamp(1, 500),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownHostPolicy {
    /// Refuse and report the fingerprint. The app shows a dialog and reconnects
    /// once the user has accepted the key.
    Reject,
    /// Accept and record. Used by CLI and by tests; never by the UI default.
    TrustOnFirstUse,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub connect_timeout: Duration,
    pub keepalive_interval: Option<Duration>,
    pub batch: BatchPolicy,
    pub term: String,
    pub unknown_host_policy: UnknownHostPolicy,
    /// Overrides the agent endpoint. Unix: a socket path. Windows: a named pipe
    /// path. `None` means `SSH_AUTH_SOCK` on Unix and the OpenSSH agent pipe on
    /// Windows, which is what almost everyone has.
    pub agent_endpoint: Option<std::path::PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(20),
            keepalive_interval: Some(Duration::from_secs(30)),
            batch: BatchPolicy::default(),
            term: "xterm-256color".to_string(),
            unknown_host_policy: UnknownHostPolicy::Reject,
            agent_endpoint: None,
        }
    }
}

pub struct Engine {
    config: EngineConfig,
    verifier: Arc<dyn KnownHostVerifier>,
}

impl Engine {
    pub fn new(verifier: Arc<dyn KnownHostVerifier>, config: EngineConfig) -> Self {
        Self { config, verifier }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Connects through the hop chain and authenticates every hop.
    pub async fn connect(&self, request: ConnectRequest) -> Result<Connection, SshError> {
        request.validate()?;

        let mut hops = request.hops.into_iter().peekable();
        let first = hops.peek().ok_or(SshError::Invalid("empty hop chain"))?;

        let socket = timeout(
            self.config.connect_timeout,
            TcpStream::connect((first.endpoint.hostname.as_str(), first.endpoint.port)),
        )
        .await
        .map_err(|_| SshError::Connect("connection timed out".to_string()))?
        .map_err(|error| {
            SshError::Connect(format!(
                "{}:{}: {error}",
                first.endpoint.hostname, first.endpoint.port
            ))
        })?;
        // Interactive keystrokes are small and latency sensitive; Nagle would
        // add up to 40 ms to every echo.
        let _ = socket.set_nodelay(true);

        let mut transport: Option<BoxedTransport> = Some(Box::new(socket));
        let mut handles: Vec<Handle<ClientHandler>> = Vec::new();

        while let Some(hop) = hops.next() {
            let next_endpoint = hops.peek().map(|next| next.endpoint.clone());
            let rejection: Arc<Mutex<Option<SshError>>> = Arc::new(Mutex::new(None));

            let handler = ClientHandler {
                host: hop.endpoint.hostname.clone(),
                port: hop.endpoint.port,
                verifier: Arc::clone(&self.verifier),
                policy: self.config.unknown_host_policy,
                rejection: Arc::clone(&rejection),
            };

            let stream = transport
                .take()
                .ok_or(SshError::Invalid("hop chain lost its transport"))?;
            let mut handle =
                match client::connect_stream(self.client_config(), stream, handler).await {
                    Ok(handle) => handle,
                    Err(error) => {
                        // The handler knows more than the transport error does.
                        let recorded = rejection.lock().ok().and_then(|slot| slot.clone());
                        return Err(recorded.unwrap_or(error));
                    }
                };

            authenticate(
                &mut handle,
                &hop.endpoint.username,
                hop.auth,
                self.config.agent_endpoint.as_deref(),
            )
            .await?;

            if let Some(next) = next_endpoint {
                let channel = handle
                    .channel_open_direct_tcpip(
                        next.hostname.clone(),
                        u32::from(next.port),
                        "127.0.0.1",
                        0,
                    )
                    .await?;
                transport = Some(Box::new(channel.into_stream()));
            }

            handles.push(handle);
        }

        let handle = handles.pop().ok_or(SshError::Invalid("empty hop chain"))?;
        Ok(Connection {
            handle,
            _jumps: handles,
            config: self.config.clone(),
            terminal: request.terminal,
        })
    }

    fn client_config(&self) -> Arc<client::Config> {
        let mut config = client::Config::default();
        config.client_id = SshId::Standard(Cow::Borrowed("SSH-2.0-Lintas_0.1"));
        config.keepalive_interval = self.config.keepalive_interval;
        config.nodelay = true;
        Arc::new(config)
    }
}

/// A cloneable request handle for opening more channels on a live connection.
///
/// `russh::client::Handle` is neither `Clone` nor `Sync` (it owns the reply
/// receiver), so the connection is given exactly one owner: [`split_connection`]
/// moves it into a driver future and hands back this handle. Anything that needs
/// a second channel, SFTP today and port forwarding next, goes through here.
#[derive(Clone)]
pub struct Opener {
    tx: mpsc::Sender<OpenRequest>,
}

type Opened = oneshot::Sender<Result<BoxedStream, SshError>>;

pub(crate) enum OpenRequest {
    Subsystem {
        name: String,
        reply: Opened,
    },
    DirectTcpip {
        host: String,
        port: u16,
        reply: Opened,
    },
}

impl Opener {
    /// Builds an opener with no connection behind it. Test-only path for code
    /// that needs the handle shape without a server.
    #[cfg(test)]
    pub(crate) fn from_sender(tx: mpsc::Sender<OpenRequest>) -> Self {
        Self { tx }
    }

    pub async fn open_subsystem(&self, name: &str) -> Result<BoxedStream, SshError> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(OpenRequest::Subsystem {
                name: name.to_string(),
                reply,
            })
            .await
            .map_err(|_| SshError::ChannelClosed)?;
        answer.await.map_err(|_| SshError::ChannelClosed)?
    }

    /// Opens a `direct-tcpip` channel. The target address is resolved by the
    /// server, not by this machine, which is the whole point of a tunnel.
    pub async fn open_direct_tcpip(&self, host: &str, port: u16) -> Result<BoxedStream, SshError> {
        let (reply, answer) = oneshot::channel();
        self.tx
            .send(OpenRequest::DirectTcpip {
                host: host.to_string(),
                port,
                reply,
            })
            .await
            .map_err(|_| SshError::ChannelClosed)?;
        answer.await.map_err(|_| SshError::ChannelClosed)?
    }
}

/// Takes ownership of the connection and returns the opener plus the future that
/// must stay alive for the connection's lifetime. Dropping every opener ends it.
pub fn split_connection(connection: Connection) -> (Opener, impl Future<Output = ()> + Send) {
    let (tx, mut rx) = mpsc::channel::<OpenRequest>(8);
    let driver = async move {
        while let Some(request) = rx.recv().await {
            match request {
                OpenRequest::Subsystem { name, reply } => {
                    let _ = reply.send(connection.open_subsystem(&name).await);
                }
                OpenRequest::DirectTcpip { host, port, reply } => {
                    let _ = reply.send(
                        connection
                            .open_direct_tcpip(&host, port)
                            .await
                            .map(|stream| Box::new(stream) as BoxedStream),
                    );
                }
            }
        }
        connection.close().await;
    };
    (Opener { tx }, driver)
}

/// An authenticated connection to the last hop, able to open channels.
pub struct Connection {
    handle: Handle<ClientHandler>,
    /// Earlier hops of the chain. Dropping these tears down the transport that
    /// the final connection rides on, so they are kept for the session lifetime.
    _jumps: Vec<Handle<ClientHandler>>,
    config: EngineConfig,
    terminal: TerminalSize,
}

impl Connection {
    pub fn terminal_size(&self) -> TerminalSize {
        self.terminal
    }

    /// Opens a subsystem channel, such as `sftp`, on this connection.
    pub async fn open_subsystem(&self, name: &str) -> Result<BoxedStream, SshError> {
        let channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, name).await?;
        Ok(Box::new(channel.into_stream()))
    }

    pub async fn open_shell(&self, size: Option<TerminalSize>) -> Result<Session, SshError> {
        let size = size.unwrap_or(self.terminal).clamped();
        let channel = self.handle.channel_open_session().await?;
        channel
            .request_pty(true, &self.config.term, size.cols, size.rows, 0, 0, &[])
            .await?;
        channel.request_shell(true).await?;
        Ok(Session::start(channel, self.config.batch))
    }

    /// Opens a forward channel. The returned stream is the SSH channel, not a
    /// local socket; the caller owns whatever listener feeds it.
    pub async fn open_direct_tcpip(
        &self,
        host: &str,
        port: u16,
    ) -> Result<impl AsyncRead + AsyncWrite + Unpin + Send + 'static, SshError> {
        let channel = self
            .handle
            .channel_open_direct_tcpip(host.to_string(), u32::from(port), "127.0.0.1", 0)
            .await?;
        Ok(channel.into_stream())
    }

    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// A PTY session with batched output.
pub struct Session {
    writer: ChannelWriteHalf<client::Msg>,
    output: mpsc::Receiver<Vec<u8>>,
    pump: JoinHandle<()>,
}

impl Session {
    fn start(channel: russh::Channel<client::Msg>, policy: BatchPolicy) -> Self {
        let (read, write) = channel.split();
        // Capacity one: the pump awaits the send, so an unread batch is what
        // stops the read loop and, through the SSH window, the server.
        let (tx, rx) = mpsc::channel(1);
        let pump = tokio::spawn(pump(read, tx, policy));
        Self {
            writer: write,
            output: rx,
            pump,
        }
    }

    pub async fn write(&self, data: &[u8]) -> Result<(), SshError> {
        self.writer
            .data(data)
            .await
            .map_err(|_| SshError::ChannelClosed)
    }

    pub async fn resize(&self, size: TerminalSize) -> Result<(), SshError> {
        let size = size.clamped();
        self.writer
            .window_change(size.cols, size.rows, 0, 0)
            .await
            .map_err(|_| SshError::ChannelClosed)
    }

    /// Next batch of output. `None` means the channel is gone.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        self.output.recv().await
    }

    pub fn into_output(self) -> mpsc::Receiver<Vec<u8>> {
        self.output
    }

    /// Splits the session so a caller can read and write concurrently. Reading
    /// borrows `&mut` while writing borrows `&`, which cannot both live inside one
    /// `select!` on the same value.
    pub fn split(self) -> (SessionWriter, mpsc::Receiver<Vec<u8>>) {
        (
            SessionWriter {
                writer: self.writer,
                pump: self.pump,
            },
            self.output,
        )
    }

    pub async fn close(self) {
        let _ = self.writer.eof().await;
        let _ = self.writer.close().await;
        self.pump.abort();
    }
}

/// The write half of a session: input, resize and close.
pub struct SessionWriter {
    writer: ChannelWriteHalf<client::Msg>,
    pump: JoinHandle<()>,
}

impl SessionWriter {
    pub async fn write(&self, data: &[u8]) -> Result<(), SshError> {
        self.writer
            .data(data)
            .await
            .map_err(|_| SshError::ChannelClosed)
    }

    pub async fn resize(&self, size: TerminalSize) -> Result<(), SshError> {
        let size = size.clamped();
        self.writer
            .window_change(size.cols, size.rows, 0, 0)
            .await
            .map_err(|_| SshError::ChannelClosed)
    }

    pub async fn close(self) {
        let _ = self.writer.eof().await;
        let _ = self.writer.close().await;
        self.pump.abort();
    }
}

async fn pump(mut read: ChannelReadHalf, tx: mpsc::Sender<Vec<u8>>, policy: BatchPolicy) {
    let mut batcher = Batcher::new(policy);
    let max_delay = policy.sanitised().max_delay;

    loop {
        // Wait for the first chunk without a timer: an idle terminal must not
        // wake up 125 times a second.
        let first = loop {
            match read.wait().await {
                Some(ChannelMsg::Data { data }) => break Some(data),
                Some(ChannelMsg::ExtendedData { data, .. }) => break Some(data),
                Some(ChannelMsg::Eof)
                | Some(ChannelMsg::Close)
                | Some(ChannelMsg::ExitStatus { .. })
                | Some(ChannelMsg::ExitSignal { .. }) => break None,
                Some(_) => continue,
                None => break None,
            }
        };

        let Some(first) = first else {
            if let Some(chunk) = batcher.take() {
                let _ = tx.send(chunk).await;
            }
            return;
        };
        batcher.push(&first);

        let deadline = tokio::time::sleep(max_delay);
        tokio::pin!(deadline);

        while !batcher.is_full() {
            tokio::select! {
                message = read.wait() => match message {
                    Some(ChannelMsg::Data { data }) => batcher.push(&data),
                    Some(ChannelMsg::ExtendedData { data, .. }) => batcher.push(&data),
                    Some(ChannelMsg::Eof)
                    | Some(ChannelMsg::Close)
                    | Some(ChannelMsg::ExitStatus { .. })
                    | Some(ChannelMsg::ExitSignal { .. }) => {
                        if let Some(chunk) = batcher.take() {
                            let _ = tx.send(chunk).await;
                        }
                        return;
                    }
                    Some(_) => {}
                    None => {
                        if let Some(chunk) = batcher.take() {
                            let _ = tx.send(chunk).await;
                        }
                        return;
                    }
                },
                _ = &mut deadline => break,
            }
        }

        if let Some(chunk) = batcher.take()
            && tx.send(chunk).await.is_err()
        {
            return;
        }
    }
}

async fn authenticate(
    handle: &mut Handle<ClientHandler>,
    username: &str,
    auth: AuthMaterial,
    agent_endpoint: Option<&std::path::Path>,
) -> Result<(), SshError> {
    let result = match auth {
        AuthMaterial::Password(password) => {
            handle
                .authenticate_password(username, password.as_str())
                .await?
        }
        AuthMaterial::Key { private_key } => {
            let key = PrivateKey::from_openssh(private_key.as_bytes())
                .map_err(|_| SshError::Unsupported("private key could not be parsed"))?;
            let key = PrivateKeyWithHashAlg::new(Arc::new(key), Some(HashAlg::Sha256));
            handle.authenticate_publickey(username, key).await?
        }
        AuthMaterial::Agent => {
            let agent = connect_agent(agent_endpoint).await?;
            return match authenticate_with_agent(handle, username, agent).await? {
                AuthResult::Success => Ok(()),
                _ => Err(SshError::AuthFailed),
            };
        }
        AuthMaterial::KeyboardInteractive => {
            return Err(SshError::Unsupported("keyboard-interactive authentication"));
        }
    };

    match result {
        AuthResult::Success => Ok(()),
        _ => Err(SshError::AuthFailed),
    }
}

/// Tries every identity the agent holds until one is accepted. The first is not
/// necessarily the right one: a typical agent holds a personal key and a work
/// key, and OpenSSH itself walks the list the same way.
async fn authenticate_with_agent<R>(
    handle: &mut Handle<ClientHandler>,
    username: &str,
    mut agent: AgentClient<R>,
) -> Result<AuthResult, SshError>
where
    R: AsyncRead + AsyncWrite + Unpin + Send,
{
    let identities = agent
        .request_identities()
        .await
        .map_err(|error| SshError::Connect(format!("ssh-agent: {error}")))?;
    if identities.is_empty() {
        return Err(SshError::Unsupported(
            "ssh-agent tidak memegang identitas; tambahkan kunci dengan ssh-add",
        ));
    }

    for identity in identities {
        // Certificate identities would need the certificate to travel with the
        // public key; plain keys are what Windows OpenSSH and pageant expose.
        let AgentIdentity::PublicKey { key, .. } = &identity else {
            continue;
        };
        match handle
            .authenticate_publickey_with(
                username.to_string(),
                key.clone(),
                Some(HashAlg::Sha256),
                &mut agent,
            )
            .await
        {
            Ok(AuthResult::Success) => return Ok(AuthResult::Success),
            // A refusal or a signer error is not fatal: the next identity may
            // still work, and the server counts the attempts either way.
            Ok(_) | Err(_) => continue,
        }
    }

    Ok(AuthResult::Failure {
        remaining_methods: russh::MethodSet::empty(),
        partial_success: false,
    })
}

#[cfg(unix)]
async fn connect_agent(
    endpoint: Option<&std::path::Path>,
) -> Result<AgentClient<tokio::net::UnixStream>, SshError> {
    let client = match endpoint {
        Some(path) => AgentClient::connect_uds(path).await,
        None => AgentClient::connect_env().await,
    };
    client.map_err(|error| match error {
        russh::keys::Error::EnvVar(_) => SshError::Unsupported(
            "SSH_AUTH_SOCK belum diset; jalankan ssh-agent atau pilih metode lain",
        ),
        russh::keys::Error::BadAuthSock => {
            SshError::Unsupported("SSH_AUTH_SOCK menunjuk ke socket yang tidak ada")
        }
        other => SshError::Connect(format!("ssh-agent: {other}")),
    })
}

#[cfg(windows)]
async fn connect_agent(
    endpoint: Option<&std::path::Path>,
) -> Result<AgentClient<tokio::net::windows::named_pipe::NamedPipeClient>, SshError> {
    // The OpenSSH for Windows agent. It only exists while the service runs, and
    // a stopped service is the most common reason agent auth fails there.
    let pipe = endpoint
        .map(|path| path.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from(r"\\.\pipe\openssh-ssh-agent"));
    AgentClient::connect_named_pipe(&pipe)
        .await
        .map_err(|error| {
            SshError::Unsupported(match error {
                _ if is_missing_pipe(&error) => {
                    "agen OpenSSH tidak berjalan; jalankan service ssh-agent"
                }
                _ => "tidak bisa menghubungi agen OpenSSH",
            })
        })
}

#[cfg(windows)]
fn is_missing_pipe(error: &russh::keys::Error) -> bool {
    matches!(error, russh::keys::Error::IO(io) if io.kind() == std::io::ErrorKind::NotFound)
}

struct ClientHandler {
    host: String,
    port: u16,
    verifier: Arc<dyn KnownHostVerifier>,
    policy: UnknownHostPolicy,
    rejection: Arc<Mutex<Option<SshError>>>,
}

impl ClientHandler {
    fn address(&self) -> HostAddress {
        HostAddress {
            hostname: self.host.clone(),
            port: self.port,
        }
    }

    fn reject(&self, error: SshError) {
        if let Ok(mut slot) = self.rejection.lock() {
            *slot = Some(error);
        }
    }
}

impl client::Handler for ClientHandler {
    type Error = SshError;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let public = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(_) => {
                return Err(SshError::Unsupported("ssh certificate host keys"));
            }
        };

        let presented = HostKeyFingerprint {
            key_type: public.algorithm().as_str().to_string(),
            sha256: public.fingerprint(HashAlg::Sha256).to_string(),
            public_key: public
                .to_openssh()
                .map(|line| line.trim().to_string())
                .unwrap_or_default(),
        };

        match self
            .verifier
            .check(&self.host, self.port, &presented)
            .await?
        {
            KnownHostVerdict::Match => Ok(true),
            KnownHostVerdict::Unknown { presented } => match self.policy {
                UnknownHostPolicy::TrustOnFirstUse => {
                    self.verifier
                        .accept(&self.host, self.port, &presented)
                        .await?;
                    Ok(true)
                }
                UnknownHostPolicy::Reject => {
                    self.reject(SshError::HostKeyUnknown {
                        presented: Box::new(presented),
                        address: Box::new(self.address()),
                    });
                    Ok(false)
                }
            },
            KnownHostVerdict::Changed { presented, stored } => {
                self.reject(SshError::HostKeyChanged {
                    presented: Box::new(presented),
                    stored: Box::new(stored),
                    address: Box::new(self.address()),
                });
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Endpoint, KnownHostVerdict};

    struct AcceptingVerifier;

    #[async_trait::async_trait]
    impl KnownHostVerifier for AcceptingVerifier {
        async fn check(
            &self,
            _host: &str,
            _port: u16,
            _presented: &HostKeyFingerprint,
        ) -> Result<KnownHostVerdict, SshError> {
            Ok(KnownHostVerdict::Match)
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

    #[test]
    fn endpoints_are_addressable() {
        let endpoint = Endpoint {
            hostname: "db".into(),
            port: 22,
            username: "ops".into(),
        };
        assert_eq!(endpoint.port, 22);
    }

    #[test]
    fn terminal_size_is_bounded() {
        assert_eq!(
            TerminalSize { cols: 0, rows: 0 }.clamped(),
            TerminalSize { cols: 1, rows: 1 }
        );
        assert_eq!(
            TerminalSize {
                cols: 5000,
                rows: 5000
            }
            .clamped(),
            TerminalSize {
                cols: 1000,
                rows: 500
            }
        );
    }

    #[test]
    fn client_id_identifies_the_client_not_the_library() {
        let engine = Engine::new(Arc::new(AcceptingVerifier), EngineConfig::default());
        let config = engine.client_config();
        assert!(matches!(
            &config.client_id,
            SshId::Standard(id) if id.contains("Lintas")
        ));
    }
}
