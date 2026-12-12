use crate::config::{Identity, ServerTls, TlsConfig};
use crate::error::NetError;
use rustls::RootCertStore;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Classical suites suffice for TAK peers; ring avoids a native toolchain.
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    static PROVIDER: OnceLock<Arc<rustls::crypto::CryptoProvider>> = OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())))
}

fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, NetError> {
    let certs: Vec<_> = CertificateDer::pem_file_iter(path)
        .map_err(|err| NetError::Certificate(format!("{}: {err}", path.display())))?
        .collect::<Result<_, _>>()
        .map_err(|err| NetError::Certificate(format!("{}: {err}", path.display())))?;
    if certs.is_empty() {
        return Err(NetError::Certificate(format!(
            "{}: no certificates",
            path.display()
        )));
    }
    Ok(certs)
}

fn private_key(path: &Path) -> Result<PrivateKeyDer<'static>, NetError> {
    PrivateKeyDer::from_pem_file(path)
        .map_err(|err| NetError::Certificate(format!("{}: {err}", path.display())))
}

fn roots(path: Option<&Path>) -> Result<RootCertStore, NetError> {
    let mut store = RootCertStore::empty();
    if let Some(path) = path {
        for cert in certificates(path)? {
            store
                .add(cert)
                .map_err(|err| NetError::Certificate(err.to_string()))?;
        }
    }
    Ok(store)
}

fn identity_pair(
    identity: &Identity,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), NetError> {
    Ok((
        certificates(&identity.cert_chain)?,
        private_key(&identity.key)?,
    ))
}

pub(crate) fn client(config: &TlsConfig) -> Result<Arc<rustls::ClientConfig>, NetError> {
    provider();
    let builder = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots(config.ca.as_deref())?);
    let client = match &config.identity {
        Some(identity) => {
            let (chain, key) = identity_pair(identity)?;
            builder.with_client_auth_cert(chain, key)?
        }
        None => builder.with_no_client_auth(),
    };
    Ok(Arc::new(client))
}

pub(crate) fn server(config: &ServerTls) -> Result<Arc<rustls::ServerConfig>, NetError> {
    provider();
    let certs = certificates(&config.cert_chain)?;
    let key = private_key(&config.key)?;
    let server = match &config.client_ca {
        Some(ca) => {
            let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
                Arc::new(roots(Some(ca))?),
                provider(),
            )
            .build()
            .map_err(|err| NetError::Certificate(err.to_string()))?;
            rustls::ServerConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()?
                .with_client_cert_verifier(verifier)
                .with_single_cert(certs, key)?
        }
        None => rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certs, key)?,
    };
    Ok(Arc::new(server))
}

pub(crate) fn server_name(
    config: &TlsConfig,
    address: &str,
) -> Result<ServerName<'static>, NetError> {
    let host = config.server_name.clone().unwrap_or_else(|| {
        address
            .rsplit_once(':')
            .map_or_else(|| address.to_owned(), |(host, _)| host.to_owned())
    });
    ServerName::try_from(host.clone())
        .map_err(|err| NetError::Certificate(format!("{host}: {err}")))
}
