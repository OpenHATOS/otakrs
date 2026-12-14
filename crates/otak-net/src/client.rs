use crate::config::ConnectionConfig;
use crate::error::NetError;
use crate::tls;
use otak_cot::{CotTime, Event};
use otak_proto::{
    ClientNegotiator, NegotiationStep, Payload, ProtocolVersion, ServerNegotiator, StreamDecoder,
    stream_encode,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub(crate) trait AsyncReadWrite: AsyncRead + AsyncWrite {}
impl<T: AsyncRead + AsyncWrite> AsyncReadWrite for T {}

pub(crate) enum Role {
    Client(ClientNegotiator),
    Server(ServerNegotiator),
}

pub(crate) enum ConnectionEvent {
    Payload(Box<Payload>),
    Pong,
}

/// One negotiated TAK stream.
pub struct Connection {
    stream: Box<dyn AsyncReadWrite + Unpin + Send>,
    decoder: StreamDecoder,
    version: ProtocolVersion,
    role: Role,
    ping_uid: String,
    now: CotTime,
    buf: Vec<u8>,
    server_uid: Option<String>,
    server_version: Option<String>,
    offered_versions: Option<Vec<u32>>,
}

impl Connection {
    pub(crate) fn new(
        stream: Box<dyn AsyncReadWrite + Unpin + Send>,
        role: Role,
        ping_uid: String,
    ) -> Self {
        Self {
            stream,
            decoder: StreamDecoder::new(ProtocolVersion::V0),
            version: ProtocolVersion::V0,
            role,
            ping_uid,
            now: CotTime::now().unwrap_or(CotTime::UNIX_EPOCH),
            buf: vec![0_u8; 16 * 1024],
            server_uid: None,
            server_version: None,
            offered_versions: None,
        }
    }

    #[must_use]
    pub fn version(&self) -> ProtocolVersion {
        self.version
    }

    /// Server UID observed in the initial `t-x-takp-v` version greeting, if any.
    #[must_use]
    pub fn server_uid(&self) -> Option<&str> {
        self.server_uid.as_deref()
    }

    /// Server version string observed in `<TakServerVersionInfo>` inside the greeting, if any.
    #[must_use]
    pub fn server_version(&self) -> Option<&str> {
        self.server_version.as_deref()
    }

    /// Protocol versions advertised by the server in its greeting, if any.
    #[must_use]
    pub fn offered_versions(&self) -> Option<&[u32]> {
        self.offered_versions.as_deref()
    }

    /// Send one application event in the negotiated version.
    ///
    /// # Errors
    /// Returns a framing or I/O error.
    pub async fn send(&mut self, event: &Event) -> Result<(), NetError> {
        let bytes = stream_encode(event, self.version)?;
        self.stream.write_all(&bytes).await?;
        self.stream.flush().await?;
        Ok(())
    }

    fn switch(&mut self, version: ProtocolVersion) {
        self.version = version;
        self.decoder.set_version(version);
    }

    /// Handle one payload; returns true when the application should see it.
    async fn handle(&mut self, event: &Event) -> Result<bool, NetError> {
        if let Some(otak_proto::Control::VersionOffer(versions)) = otak_proto::classify(event) {
            if self.server_uid.is_none() && !event.uid.is_empty() {
                self.server_uid = Some(event.uid.clone());
            }
            if self.offered_versions.is_none() {
                self.offered_versions = Some(versions);
            }
            if self.server_version.is_none() {
                self.server_version = extract_server_version(event);
            }
        }
        let step = match &mut self.role {
            Role::Client(negotiator) => negotiator.on_event(event, self.now),
            Role::Server(negotiator) => negotiator.on_event(event, self.now),
        };
        match step {
            NegotiationStep::Pass => return Ok(true),
            NegotiationStep::Consumed => {}
            NegotiationStep::Send(response) => self.send(&response).await?,
            NegotiationStep::Switch(version) => self.switch(version),
            NegotiationStep::SendThenSwitch(response, version) => {
                self.send(&response).await?;
                self.switch(version);
            }
        }
        Ok(false)
    }

    /// Read the next application payload. Control traffic is answered in place.
    ///
    /// # Errors
    /// Returns an error when the peer closes or framing fails.
    pub async fn next(&mut self) -> Result<Payload, NetError> {
        loop {
            if let ConnectionEvent::Payload(payload) = self.next_event().await? {
                return Ok(*payload);
            }
        }
    }

    pub(crate) async fn next_event(&mut self) -> Result<ConnectionEvent, NetError> {
        loop {
            if let Some(payload) = self.decoder.next() {
                let payload = payload?;
                let is_pong = matches!(
                    otak_proto::classify(payload.event()),
                    Some(otak_proto::Control::Pong)
                );
                if self.handle(payload.event()).await? {
                    return Ok(ConnectionEvent::Payload(Box::new(payload)));
                }
                if is_pong {
                    return Ok(ConnectionEvent::Pong);
                }
                continue;
            }
            let read = self.stream.read(&mut self.buf).await?;
            if read == 0 {
                return Err(NetError::Closed);
            }
            self.decoder.push(&self.buf[..read]);
        }
    }

    /// Consume control traffic until v1 is active or `timeout` elapses.
    ///
    /// Application payloads received during the exchange are discarded.
    ///
    /// # Errors
    /// Returns an I/O or framing error.
    pub async fn handshake(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<ProtocolVersion, NetError> {
        let deadline = tokio::time::Instant::now() + timeout;
        while self.version == ProtocolVersion::V0 {
            match tokio::time::timeout_at(deadline, self.next()).await {
                Err(_) => break,
                Ok(result) => {
                    result?;
                }
            }
        }
        Ok(self.version)
    }

    /// Send a keepalive ping in the negotiated version.
    ///
    /// # Errors
    /// Returns a framing or I/O error.
    pub async fn ping(&mut self) -> Result<(), NetError> {
        let now = CotTime::now().unwrap_or(self.now);
        let ping = otak_proto::ping(&self.ping_uid, now);
        self.send(&ping).await
    }

    /// Shut the stream down.
    ///
    /// # Errors
    /// Returns an I/O error.
    pub async fn close(mut self) -> Result<(), NetError> {
        self.stream.shutdown().await?;
        Ok(())
    }
}

/// Connect a client stream; the negotiator switches to v1 when the server accepts.
///
/// # Errors
/// Returns a TLS, I/O or configuration error.
pub async fn connect(config: &ConnectionConfig) -> Result<Connection, NetError> {
    let tcp = TcpStream::connect(&config.address).await?;
    tcp.set_nodelay(true)?;
    let stream: Box<dyn AsyncReadWrite + Unpin + Send> = match &config.tls {
        Some(settings) => {
            let client = tls::client(settings)?;
            let name = tls::server_name(settings, &config.address)?;
            Box::new(
                tokio_rustls::TlsConnector::from(client)
                    .connect(name, tcp)
                    .await?,
            )
        }
        None => Box::new(tcp),
    };
    Ok(Connection::new(
        stream,
        Role::Client(ClientNegotiator::new(ProtocolVersion::V1)),
        "otakrs".into(),
    ))
}

fn extract_server_version(event: &Event) -> Option<String> {
    for element in &event.detail.elements {
        for needle in ["serverVersion=\"", "serverVersion='"] {
            if let Some(start) = element.inner_xml.find(needle) {
                let rest = &element.inner_xml[start + needle.len()..];
                let quote = if needle.ends_with('"') { '"' } else { '\'' };
                if let Some(end) = rest.find(quote) {
                    let version = &rest[..end];
                    if !version.is_empty() {
                        return Some(version.to_owned());
                    }
                }
            }
        }
    }
    None
}
