use crate::client::{Connection, ConnectionEvent};
use crate::config::ReconnectConfig;
use crate::error::NetError;
use otak_cot::Event;
use otak_proto::{Payload, ProtocolVersion};
use tokio::time::{Instant, sleep, sleep_until};

/// Auto-reconnecting TAK stream client with exponential backoff and `CoT` ping keepalive.
pub struct ReconnectingClient {
    config: ReconnectConfig,
    connection: Option<Connection>,
    attempt: u32,
    connected_once: bool,
    reconnects: u64,
    next_ping: Option<Instant>,
    pong_deadline: Option<Instant>,
}

impl ReconnectingClient {
    /// Create a reconnecting client without connecting immediately.
    #[must_use]
    pub fn new(config: ReconnectConfig) -> Self {
        Self {
            config,
            connection: None,
            attempt: 0,
            connected_once: false,
            reconnects: 0,
            next_ping: None,
            pong_deadline: None,
        }
    }

    /// Establish the initial connection immediately.
    ///
    /// # Errors
    /// Returns a TLS, I/O, or configuration error if the initial connection attempt fails.
    pub async fn connect(config: ReconnectConfig) -> Result<Self, NetError> {
        let connection = crate::connect(&config.connection).await?;
        let mut client = Self::new(config);
        client.set_connection(connection);
        Ok(client)
    }

    /// Whether a stream is currently connected.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    /// Number of times the client has reconnected after losing an established session.
    #[must_use]
    pub fn reconnect_count(&self) -> u64 {
        self.reconnects
    }

    /// Negotiated protocol version of the active connection, if connected.
    #[must_use]
    pub fn version(&self) -> Option<ProtocolVersion> {
        self.connection.as_ref().map(Connection::version)
    }

    fn set_connection(&mut self, connection: Connection) {
        if self.connected_once {
            self.reconnects = self.reconnects.saturating_add(1);
        }
        self.connected_once = true;
        self.attempt = 0;
        self.connection = Some(connection);
        self.pong_deadline = None;
        self.arm_next_ping();
    }

    fn drop_connection(&mut self) {
        self.connection = None;
        self.next_ping = None;
        self.pong_deadline = None;
    }

    fn arm_next_ping(&mut self) {
        self.next_ping = self
            .config
            .keepalive
            .as_ref()
            .map(|keepalive| Instant::now() + keepalive.ping_interval);
    }

    async fn ensure_connected(&mut self) -> Result<&mut Connection, NetError> {
        if self.connection.is_none() {
            loop {
                match crate::connect(&self.config.connection).await {
                    Ok(connection) => {
                        self.set_connection(connection);
                        break;
                    }
                    Err(NetError::Certificate(msg)) => return Err(NetError::Certificate(msg)),
                    Err(_) => {
                        let delay = self.config.backoff.delay_for_attempt(self.attempt);
                        self.attempt = self.attempt.saturating_add(1);
                        sleep(delay).await;
                    }
                }
            }
        }
        Ok(self
            .connection
            .as_mut()
            .expect("connection is always populated before returning"))
    }

    /// Send one application event, reconnecting with backoff if the stream is down.
    ///
    /// # Errors
    /// Returns a framing or configuration error that cannot be resolved by reconnecting.
    pub async fn send(&mut self, event: &Event) -> Result<(), NetError> {
        loop {
            let result = self.ensure_connected().await?.send(event).await;
            match result {
                Ok(()) => return Ok(()),
                Err(NetError::Io(_) | NetError::Closed | NetError::Tls(_)) => {
                    self.drop_connection();
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Read the next application payload, driving ping keepalive and reconnecting on drop or pong timeout.
    ///
    /// # Errors
    /// Returns a framing or configuration error that cannot be resolved by reconnecting.
    pub async fn next(&mut self) -> Result<Payload, NetError> {
        enum Step {
            Read(Result<ConnectionEvent, NetError>),
            PongTimeout,
            SendPing,
        }

        loop {
            let pong_deadline = self.pong_deadline;
            let next_ping = if pong_deadline.is_none() {
                self.next_ping
            } else {
                None
            };
            let pong_timeout = self
                .config
                .keepalive
                .as_ref()
                .map(|keepalive| keepalive.pong_timeout);

            let conn = self.ensure_connected().await?;
            let step = tokio::select! {
                res = conn.next_event() => Step::Read(res),
                () = async {
                    match pong_deadline {
                        Some(deadline) => sleep_until(deadline).await,
                        None => std::future::pending::<()>().await,
                    }
                }, if pong_deadline.is_some() => Step::PongTimeout,
                () = async {
                    match next_ping {
                        Some(when) => sleep_until(when).await,
                        None => std::future::pending::<()>().await,
                    }
                }, if next_ping.is_some() => Step::SendPing,
            };

            match step {
                Step::Read(Ok(ConnectionEvent::Payload(payload))) => return Ok(*payload),
                Step::Read(Ok(ConnectionEvent::Pong)) => {
                    self.pong_deadline = None;
                    self.arm_next_ping();
                }
                Step::Read(Err(NetError::Io(_) | NetError::Closed | NetError::Tls(_)))
                | Step::PongTimeout => {
                    self.drop_connection();
                }
                Step::Read(Err(err)) => {
                    self.drop_connection();
                    return Err(err);
                }
                Step::SendPing => {
                    let ping_result = self.ensure_connected().await?.ping().await;
                    match ping_result {
                        Ok(()) => {
                            self.next_ping = None;
                            self.pong_deadline =
                                pong_timeout.map(|timeout| Instant::now() + timeout);
                        }
                        Err(_) => self.drop_connection(),
                    }
                }
            }
        }
    }
}
