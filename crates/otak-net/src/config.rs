use std::path::PathBuf;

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
