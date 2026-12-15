#![doc = include_str!("../README.md")]

use p12_keystore::{Certificate as P12Certificate, KeyStore, KeyStoreEntry, PrivateKeyChain};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use rsa::PrivateKey as RsaPrivateKey;
use rsa::pkcs8::EncodePrivateKey;
use rustls_pki_types::PrivateKeyDer;
use rustls_pki_types::PrivatePkcs8KeyDer;
use std::collections::HashSet;
use x509_parser::prelude::{FromDer, X509Certificate};

/// Errors produced by PKI operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PkiError {
    #[error("key generation failed: {0}")]
    KeyGen(String),
    #[error("CSR generation failed: {0}")]
    Csr(String),
    #[error("invalid PKCS#12 passphrase")]
    Passphrase,
    #[error("PKCS#12 error: {0}")]
    Pkcs12(String),
    #[error("certificate error: {0}")]
    Certificate(String),
}

/// Supported client key algorithms for TAK enrollment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAlgorithm {
    /// ECDSA P-256 (`secp256r1`).
    P256,
    /// 2048-bit RSA.
    Rsa2048,
}

/// Generated certificate signing request in DER and PEM encodings.
#[derive(Debug, Clone)]
pub struct Csr {
    der: Vec<u8>,
    pem: String,
}

impl Csr {
    /// DER-encoded PKCS#10 CSR bytes.
    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// PEM-encoded PKCS#10 CSR.
    #[must_use]
    pub fn pem(&self) -> &str {
        &self.pem
    }
}

/// Generated or loaded client private key pair.
pub struct ClientKeyPair {
    key_pair: KeyPair,
    pkcs8_der: Vec<u8>,
}

impl ClientKeyPair {
    /// Generate a new client key pair for `algorithm`.
    ///
    /// # Errors
    /// Returns [`PkiError::KeyGen`] if key generation fails.
    pub fn generate(algorithm: KeyAlgorithm) -> Result<Self, PkiError> {
        match algorithm {
            KeyAlgorithm::P256 => {
                let key_pair = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
                    .map_err(|err| PkiError::KeyGen(err.to_string()))?;
                let pkcs8_der = key_pair.serialize_der();
                Ok(Self {
                    key_pair,
                    pkcs8_der,
                })
            }
            KeyAlgorithm::Rsa2048 => {
                let rsa_key = RsaPrivateKey::new(&mut getrandom::SysRng, 2048)
                    .map_err(|err| PkiError::KeyGen(err.to_string()))?;
                let doc = rsa_key
                    .to_pkcs8_der()
                    .map_err(|err| PkiError::KeyGen(err.to_string()))?;
                let pkcs8_der = doc.as_bytes().to_vec();
                let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8_der.clone()));
                let key_pair = KeyPair::from_der_and_sign_algo(&der, &rcgen::PKCS_RSA_SHA256)
                    .map_err(|err| PkiError::KeyGen(err.to_string()))?;
                Ok(Self {
                    key_pair,
                    pkcs8_der,
                })
            }
        }
    }

    /// Load a key pair from a PKCS#8 PEM string.
    ///
    /// # Errors
    /// Returns [`PkiError::KeyGen`] if parsing fails.
    pub fn from_pkcs8_pem(pem: &str) -> Result<Self, PkiError> {
        let key_pair = KeyPair::from_pem(pem).map_err(|err| PkiError::KeyGen(err.to_string()))?;
        let pkcs8_der = key_pair.serialize_der();
        Ok(Self {
            key_pair,
            pkcs8_der,
        })
    }

    /// PKCS#8 PEM representation of the private key.
    #[must_use]
    pub fn private_key_pem(&self) -> String {
        self.key_pair.serialize_pem()
    }

    /// PKCS#8 DER bytes of the private key.
    #[must_use]
    pub fn private_key_der(&self) -> &[u8] {
        &self.pkcs8_der
    }

    /// Build a PKCS#10 CSR with subject `CN=<common_name>` and optional `O=<organization>`.
    ///
    /// # Errors
    /// Returns [`PkiError::Csr`] if CSR creation fails.
    pub fn create_csr(
        &self,
        common_name: &str,
        organization: Option<&str>,
    ) -> Result<Csr, PkiError> {
        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, common_name);
        if let Some(org) = organization {
            dn.push(DnType::OrganizationName, org);
        }
        params.distinguished_name = dn;
        let csr = params
            .serialize_request(&self.key_pair)
            .map_err(|err| PkiError::Csr(err.to_string()))?;
        let pem = csr.pem().map_err(|err| PkiError::Csr(err.to_string()))?;
        let der = csr.der().to_vec();
        Ok(Csr { der, pem })
    }
}

/// Decoded client identity extracted from a PKCS#12 keystore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityMaterial {
    /// PKCS#8 DER-encoded private key.
    pub key_der: Vec<u8>,
    /// Ordered X.509 DER certificate chain (leaf first, root last).
    pub chain_der: Vec<Vec<u8>>,
}

/// Order a set of DER-encoded X.509 certificates from leaf to root.
///
/// # Errors
/// Returns [`PkiError::Certificate`] if `certs_der` is empty or contains invalid X.509 DER.
pub fn order_chain(certs_der: Vec<Vec<u8>>) -> Result<Vec<Vec<u8>>, PkiError> {
    if certs_der.is_empty() {
        return Err(PkiError::Certificate("certificate chain is empty".into()));
    }
    if certs_der.len() == 1 {
        let _ = X509Certificate::from_der(&certs_der[0])
            .map_err(|err| PkiError::Certificate(err.to_string()))?;
        return Ok(certs_der);
    }

    let mut subjects = Vec::with_capacity(certs_der.len());
    let mut issuers = Vec::with_capacity(certs_der.len());
    for der in &certs_der {
        let (_, cert) =
            X509Certificate::from_der(der).map_err(|err| PkiError::Certificate(err.to_string()))?;
        subjects.push(cert.subject().as_raw().to_vec());
        issuers.push(cert.issuer().as_raw().to_vec());
    }

    // A leaf certificate's subject does not appear as the issuer of any other certificate.
    let issuer_set: HashSet<&[u8]> = issuers.iter().map(Vec::as_slice).collect();
    let leaf_idx = (0..certs_der.len())
        .find(|&idx| !issuer_set.contains(subjects[idx].as_slice()))
        .unwrap_or(0);

    let mut ordered = Vec::with_capacity(certs_der.len());
    let mut used = vec![false; certs_der.len()];
    let mut current = leaf_idx;
    loop {
        used[current] = true;
        ordered.push(certs_der[current].clone());
        let next =
            (0..certs_der.len()).find(|&idx| !used[idx] && subjects[idx] == issuers[current]);
        match next {
            Some(idx) => current = idx,
            None => break,
        }
    }
    for (idx, der) in certs_der.into_iter().enumerate() {
        if !used[idx] {
            ordered.push(der);
        }
    }
    Ok(ordered)
}

/// Write a client identity (PKCS#8 key + ordered certificate chain) to a PKCS#12 bundle.
///
/// # Errors
/// Returns [`PkiError::Certificate`] or [`PkiError::Pkcs12`] if inputs are invalid or encoding fails.
pub fn write_identity_pkcs12(
    alias: &str,
    key_der: &[u8],
    chain_der: Vec<Vec<u8>>,
    password: &str,
) -> Result<Vec<u8>, PkiError> {
    let ordered = order_chain(chain_der)?;
    let certs: Vec<P12Certificate> = ordered
        .iter()
        .map(|der| P12Certificate::from_der(der))
        .collect::<Result<_, _>>()
        .map_err(|err| PkiError::Certificate(err.to_string()))?;
    let key = p12_keystore::PrivateKey::from_der(key_der)
        .map_err(|err| PkiError::Pkcs12(err.to_string()))?;
    let chain = PrivateKeyChain::new(alias, key, certs);
    let mut store = KeyStore::new();
    store.add_entry(alias, KeyStoreEntry::PrivateKeyChain(chain));
    store
        .writer(password)
        .write()
        .map_err(|err| PkiError::Pkcs12(err.to_string()))
}

/// Read a client identity (PKCS#8 key + ordered certificate chain) from a PKCS#12 bundle.
///
/// # Errors
/// Returns [`PkiError::Passphrase`] on wrong password, or [`PkiError::Pkcs12`] if no identity is found.
pub fn read_identity_pkcs12(bytes: &[u8], password: &str) -> Result<IdentityMaterial, PkiError> {
    let store = KeyStore::from_pkcs12(bytes, password, p12_keystore::Pkcs12ImportPolicy::Strict)
        .map_err(map_p12_error)?;
    let Some((_, chain)) = store.private_key_chain() else {
        return Err(PkiError::Pkcs12(
            "PKCS#12 bundle contains no private key chain".into(),
        ));
    };
    let certs_der: Vec<Vec<u8>> = chain
        .certs()
        .iter()
        .map(|cert| cert.as_der().to_vec())
        .collect();
    let ordered = order_chain(certs_der)?;
    Ok(IdentityMaterial {
        key_der: chain.key().as_der().to_vec(),
        chain_der: ordered,
    })
}

/// Write a CA truststore (certificates only, no private keys) to a PKCS#12 bundle.
///
/// # Errors
/// Returns [`PkiError::Certificate`] or [`PkiError::Pkcs12`] if encoding fails.
pub fn write_truststore_pkcs12(certs_der: &[Vec<u8>], password: &str) -> Result<Vec<u8>, PkiError> {
    if certs_der.is_empty() {
        return Err(PkiError::Certificate(
            "truststore has no certificates".into(),
        ));
    }
    let mut store = KeyStore::new();
    for (idx, der) in certs_der.iter().enumerate() {
        let cert =
            P12Certificate::from_der(der).map_err(|err| PkiError::Certificate(err.to_string()))?;
        store.add_entry(&format!("ca-{idx}"), KeyStoreEntry::Certificate(cert));
    }
    store
        .writer(password)
        .write()
        .map_err(|err| PkiError::Pkcs12(err.to_string()))
}

/// Read trusted CA certificates from a PKCS#12 truststore.
///
/// # Errors
/// Returns [`PkiError::Passphrase`] on wrong password, or [`PkiError::Pkcs12`] on malformed input.
pub fn read_truststore_pkcs12(bytes: &[u8], password: &str) -> Result<Vec<Vec<u8>>, PkiError> {
    let store = KeyStore::from_pkcs12(bytes, password, p12_keystore::Pkcs12ImportPolicy::Strict)
        .map_err(map_p12_error)?;
    let mut certs = Vec::new();
    for (_, entry) in store.entries() {
        if let KeyStoreEntry::Certificate(cert) = entry {
            certs.push(cert.as_der().to_vec());
        }
    }
    if certs.is_empty() {
        return Err(PkiError::Pkcs12(
            "PKCS#12 truststore contains no certificates".into(),
        ));
    }
    Ok(certs)
}

fn map_p12_error(err: p12_keystore::error::Error) -> PkiError {
    match err {
        p12_keystore::error::Error::MacError(_)
        | p12_keystore::error::Error::UnpadError
        | p12_keystore::error::Error::Pkcs5Error(_) => PkiError::Passphrase,
        other => PkiError::Pkcs12(other.to_string()),
    }
}
