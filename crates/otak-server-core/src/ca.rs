use crate::CoreError;
use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DistinguishedName,
    DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
};
use rustls_pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::Path;
use x509_parser::prelude::{FromDer, X509Certificate};

/// Server Certificate Authority with PKCS#12 encrypted-at-rest persistence.
pub struct ServerCa {
    ca_der: Vec<u8>,
    issuer: Issuer<'static, KeyPair>,
}

impl ServerCa {
    /// Generate a new P-256 CA and save its private key and certificate encrypted at rest in a PKCS#12 file.
    ///
    /// # Errors
    /// Returns [`CoreError`] if key generation, signing, or file writing fails.
    pub fn generate_and_save(
        common_name: &str,
        organization: &str,
        p12_path: &Path,
        passphrase: &str,
    ) -> Result<Self, CoreError> {
        let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|err| CoreError::Storage(format!("CA keygen failed: {err}")))?;
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, common_name);
        dn.push(DnType::OrganizationName, organization);
        params.distinguished_name = dn;
        let cert = params
            .self_signed(&ca_key)
            .map_err(|err| CoreError::Storage(format!("CA self-sign failed: {err}")))?;
        let ca_der = cert.der().to_vec();
        let p12 = otak_pki::write_identity_pkcs12(
            "otak-ca",
            &ca_key.serialize_der(),
            vec![ca_der.clone()],
            passphrase,
        )
        .map_err(|err| CoreError::Storage(err.to_string()))?;
        std::fs::write(p12_path, p12)
            .map_err(|err| CoreError::Storage(format!("{}: {err}", p12_path.display())))?;
        let issuer = Issuer::new(params, ca_key);
        Ok(Self { ca_der, issuer })
    }

    /// Load an encrypted PKCS#12 CA keystore from disk.
    ///
    /// # Errors
    /// Returns [`CoreError`] on I/O failure, wrong passphrase, or malformed CA certificate/key.
    pub fn load_encrypted(p12_path: &Path, passphrase: &str) -> Result<Self, CoreError> {
        let bytes = std::fs::read(p12_path)
            .map_err(|err| CoreError::Storage(format!("{}: {err}", p12_path.display())))?;
        let material = otak_pki::read_identity_pkcs12(&bytes, passphrase)
            .map_err(|err| CoreError::Storage(err.to_string()))?;
        let ca_der = material
            .chain_der
            .first()
            .cloned()
            .ok_or_else(|| CoreError::Storage("CA PKCS#12 contains no certificate".into()))?;
        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(material.key_der));
        let ca_key = KeyPair::from_der_and_sign_algo(&key_der, &rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|err| CoreError::Storage(format!("invalid CA key: {err}")))?;
        let issuer = Issuer::from_ca_cert_der(&ca_der.clone().into(), ca_key)
            .map_err(|err| CoreError::Storage(format!("invalid CA cert: {err}")))?;
        Ok(Self { ca_der, issuer })
    }

    /// DER-encoded CA certificate.
    #[must_use]
    pub fn ca_cert_der(&self) -> &[u8] {
        &self.ca_der
    }

    /// Sign a client PKCS#10 CSR after verifying that its subject CN equals `expected_cn`.
    ///
    /// # Errors
    /// Returns [`CoreError`] if the CSR is malformed, its CN does not match `expected_cn`, or signing fails.
    pub fn sign_client_csr(&self, csr_pem: &str, expected_cn: &str) -> Result<Vec<u8>, CoreError> {
        let mut csr = CertificateSigningRequestParams::from_pem(csr_pem)
            .map_err(|err| CoreError::Storage(format!("invalid CSR: {err}")))?;
        let cn = csr.params.distinguished_name.get(&DnType::CommonName);
        let cn_str = match cn {
            Some(rcgen::DnValue::Utf8String(s)) => s.as_str(),
            Some(rcgen::DnValue::PrintableString(s)) => s.as_str(),
            _ => "",
        };
        if cn_str != expected_cn {
            return Err(CoreError::Storage(format!(
                "CSR CN `{cn_str}` does not match authenticated user `{expected_cn}`"
            )));
        }
        csr.params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let signed = csr
            .signed_by(&self.issuer)
            .map_err(|err| CoreError::Storage(format!("CSR signing failed: {err}")))?;
        // Sanity check that the issued cert parses cleanly as X.509.
        let _ = X509Certificate::from_der(signed.der().as_ref())
            .map_err(|err| CoreError::Storage(format!("issued cert invalid: {err}")))?;
        Ok(signed.der().to_vec())
    }
}
