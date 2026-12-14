use otak_proto::ProtocolVersion;
use std::net::Ipv4Addr;
use std::path::PathBuf;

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

/// PEM encoded client certificate chain and key.
#[derive(Debug, Clone)]
pub struct Identity {
    pub cert_chain: PathBuf,
    pub key: PathBuf,
}

/// Server-side TLS material.
#[derive(Debug, Clone)]
pub struct ServerTls {
    pub cert_chain: PathBuf,
    pub key: PathBuf,
    /// Require and trust these client certificates.
    pub client_ca: Option<PathBuf>,
}
