use otak_proto::ProtocolVersion;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

/// Default TAK SA multicast group (`239.2.3.1`).
pub const DEFAULT_MESH_GROUP: Ipv4Addr = Ipv4Addr::new(239, 2, 3, 1);

/// Default TAK SA multicast port (`6969`).
pub const DEFAULT_MESH_PORT: u16 = 6969;

/// Configuration for a UDP multicast mesh socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshConfig {
    /// IPv4 multicast group address to join and send to.
    pub group: Ipv4Addr,
    /// UDP port to bind and send to.
    pub port: u16,
    /// Local IPv4 interface address for multicast membership and egress.
    pub interface: Ipv4Addr,
    /// Protocol version used by [`crate::MeshSocket::send`].
    pub send_version: ProtocolVersion,
    /// Whether multicast datagrams loop back to local sockets.
    pub multicast_loop: bool,
    /// IPv4 multicast time-to-live.
    pub ttl: u32,
}

impl Default for MeshConfig {
    fn default() -> Self {
        Self {
            group: DEFAULT_MESH_GROUP,
            port: DEFAULT_MESH_PORT,
            interface: Ipv4Addr::UNSPECIFIED,
            send_version: ProtocolVersion::V1,
            multicast_loop: true,
            ttl: 1,
        }
    }
}

/// Where to connect and how to secure the stream.
#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    pub address: String,
    pub tls: Option<TlsConfig>,
}

/// TLS material for one direction of a connection.
#[derive(Debug, Clone, Default)]
pub struct TlsConfig {
    /// SNI name; defaults to the host part of the address.
    pub server_name: Option<String>,
    /// PEM file with the trusted CA certificate.
    pub ca: Option<PathBuf>,
    /// Client certificate and key for mutual TLS.
    pub identity: Option<Identity>,
}

/// Client certificate chain and private key for mutual TLS.
#[derive(Clone)]
pub enum Identity {
    /// PEM-encoded certificate chain and private key files.
    Pem {
        /// Path to the PEM certificate chain file.
        cert_chain: PathBuf,
        /// Path to the PEM private key file.
        key: PathBuf,
    },
    /// PKCS#12 (`.p12` / `.pfx`) keystore file and passphrase.
    Pkcs12 {
        /// Path to the PKCS#12 keystore file.
        path: PathBuf,
        /// Passphrase protecting the keystore.
        passphrase: String,
    },
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pem { cert_chain, key } => f
                .debug_struct("Pem")
                .field("cert_chain", cert_chain)
                .field("key", key)
                .finish(),
            Self::Pkcs12 { path, .. } => f
                .debug_struct("Pkcs12")
                .field("path", path)
                .field("passphrase", &"<redacted>")
                .finish(),
        }
    }
}

/// Server-side TLS material.
#[derive(Debug, Clone)]
pub struct ServerTls {
    pub cert_chain: PathBuf,
    pub key: PathBuf,
    /// Require and trust these client certificates.
    pub client_ca: Option<PathBuf>,
}

/// Exponential backoff with jitter for stream reconnects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackoffConfig {
    /// Delay before the first retry.
    pub initial: Duration,
    /// Maximum delay between retries.
    pub max: Duration,
    /// Multiplicative factor applied per consecutive failure.
    pub factor: u32,
    /// Symmetric jitter percentage in `0..=100`.
    pub jitter_percent: u8,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(250),
            max: Duration::from_secs(30),
            factor: 2,
            jitter_percent: 20,
        }
    }
}

impl BackoffConfig {
    /// Compute the retry delay for zero-based `attempt`.
    #[must_use]
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let max_ns = self.max.as_nanos();
        let factor = u128::from(self.factor.max(1));
        let base_ns = self
            .initial
            .as_nanos()
            .saturating_mul(factor.saturating_pow(attempt))
            .min(max_ns);
        let jitter = self.jitter_percent.min(100);
        if jitter == 0 || base_ns == 0 {
            return Duration::from_nanos(u64::try_from(base_ns).unwrap_or(u64::MAX));
        }

        let span = base_ns.saturating_mul(u128::from(jitter)) / 100;
        let width = span.saturating_mul(2).saturating_add(1);
        let sample = u128::from(RandomState::new().hash_one(attempt));
        let offset = sample % width;
        let jittered = base_ns
            .saturating_sub(span)
            .saturating_add(offset)
            .min(max_ns);
        Duration::from_nanos(u64::try_from(jittered).unwrap_or(u64::MAX))
    }
}

/// `CoT` ping keepalive interval and pong timeout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepaliveConfig {
    /// How long to wait before sending a keepalive ping.
    pub ping_interval: Duration,
    /// How long to wait for a pong after sending a keepalive ping.
    pub pong_timeout: Duration,
}

impl Default for KeepaliveConfig {
    fn default() -> Self {
        Self {
            ping_interval: Duration::from_secs(30),
            pong_timeout: Duration::from_secs(10),
        }
    }
}

/// Reconnection and keepalive settings for [`crate::ReconnectingClient`].
#[derive(Debug, Clone)]
pub struct ReconnectConfig {
    /// Target address and optional TLS settings.
    pub connection: ConnectionConfig,
    /// Retry delay schedule after failed connects or dropped streams.
    pub backoff: BackoffConfig,
    /// Optional `CoT` ping/pong keepalive settings.
    pub keepalive: Option<KeepaliveConfig>,
}

impl ReconnectConfig {
    /// Create a reconnect configuration with default backoff and keepalive settings.
    #[must_use]
    pub fn new(connection: ConnectionConfig) -> Self {
        Self {
            connection,
            backoff: BackoffConfig::default(),
            keepalive: Some(KeepaliveConfig::default()),
        }
    }
}
