#![doc = include_str!("../README.md")]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use quick_xml::XmlVersion;
use quick_xml::events::Event as XmlEvent;
use quick_xml::reader::Reader;
use std::collections::BTreeMap;

/// Errors returned by [`MartiClient`] and response parsers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MartiError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Marti API returned HTTP {status}: {body}")]
    Status { status: u16, body: String },
    #[error("failed to parse Marti response: {0}")]
    Parse(String),
    #[error("invalid base64 certificate payload: {0}")]
    Base64(String),
}

/// Authentication credentials for Marti enrollment endpoints on port 8446.
#[derive(Clone)]
pub enum Auth {
    /// HTTP Basic authentication (username and password).
    Basic { username: String, password: String },
    /// `OAuth2` / JWT bearer token.
    Bearer(String),
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Basic { username, .. } => f
                .debug_struct("Basic")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            Self::Bearer(_) => f.debug_tuple("Bearer").field(&"<redacted>").finish(),
        }
    }
}

/// One subject distinguished-name attribute returned by `GET /Marti/api/tls/config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEntry {
    pub name: String,
    pub value: String,
}

/// Certificate subject template and validity returned by `GET /Marti/api/tls/config`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CertificateConfig {
    pub validity_days: Option<u32>,
    pub name_entries: Vec<NameEntry>,
}

/// Response representation requested via `Accept` on `POST /Marti/api/tls/signClient/v2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnrollmentFormat {
    #[default]
    Json,
    Xml,
}

/// Signed client certificate and issuer CA chain returned by `POST /Marti/api/tls/signClient/v2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedCertificate {
    /// DER-encoded signed client leaf certificate.
    pub signed_cert_der: Vec<u8>,
    /// DER-encoded CA certificates ordered from immediate issuer upward (`ca0`, `ca1`, ...).
    pub ca_chain_der: Vec<Vec<u8>>,
}

impl SignedCertificate {
    /// Full certificate chain starting with the leaf followed by the CA certificates.
    #[must_use]
    pub fn full_chain_der(&self) -> Vec<Vec<u8>> {
        let mut chain = Vec::with_capacity(1 + self.ca_chain_der.len());
        chain.push(self.signed_cert_der.clone());
        chain.extend(self.ca_chain_der.iter().cloned());
        chain
    }
}

/// Parse XML returned by `GET /Marti/api/tls/config`.
///
/// # Errors
/// Returns [`MartiError::Parse`] on malformed XML.
pub fn parse_certificate_config_xml(xml: &str) -> Result<CertificateConfig, MartiError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut config = CertificateConfig::default();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(node) | XmlEvent::Empty(node)) => match node.local_name().as_ref() {
                b"certificateConfig" => {
                    if let Some(days) = attr(&node, "validityDays") {
                        config.validity_days = days.parse().ok();
                    }
                }
                b"nameEntry" => {
                    if let (Some(name), Some(value)) = (attr(&node, "name"), attr(&node, "value")) {
                        config.name_entries.push(NameEntry { name, value });
                    }
                }
                _ => {}
            },
            Ok(XmlEvent::Eof) => break,
            Err(err) => return Err(MartiError::Parse(err.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(config)
}

/// Parse JSON returned by `POST /Marti/api/tls/signClient/v2` (`Accept: application/json`).
///
/// # Errors
/// Returns [`MartiError::Parse`] or [`MartiError::Base64`] if `signedCert` is missing or invalid.
pub fn parse_sign_client_json(json: &str) -> Result<SignedCertificate, MartiError> {
    let map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(json).map_err(|err| MartiError::Parse(err.to_string()))?;
    let signed_b64 = map
        .get("signedCert")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| MartiError::Parse("missing `signedCert` field".into()))?;
    let signed_cert_der = decode_cert_b64(signed_b64)?;

    let mut cas: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for (key, value) in &map {
        if let Some(suffix) = key.strip_prefix("ca")
            && let Ok(index) = suffix.parse::<usize>()
            && let Some(b64) = value.as_str()
        {
            cas.insert(index, decode_cert_b64(b64)?);
        }
    }

    Ok(SignedCertificate {
        signed_cert_der,
        ca_chain_der: cas.into_values().collect(),
    })
}

/// Parse XML returned by `POST /Marti/api/tls/signClient/v2` (`Accept: application/xml`).
///
/// # Errors
/// Returns [`MartiError::Parse`] or [`MartiError::Base64`] if `<signedCert>` is missing or invalid.
pub fn parse_sign_client_xml(xml: &str) -> Result<SignedCertificate, MartiError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut current: Option<String> = None;
    let mut signed_cert_der: Option<Vec<u8>> = None;
    let mut ca_chain_der = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(node)) => {
                let name = std::str::from_utf8(node.local_name().as_ref())
                    .unwrap_or_default()
                    .to_owned();
                current = Some(name);
            }
            Ok(XmlEvent::Text(text)) => {
                let raw = text
                    .decode()
                    .map_err(|err| MartiError::Parse(err.to_string()))?;
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    match current.as_deref() {
                        Some("signedCert") => signed_cert_der = Some(decode_cert_b64(trimmed)?),
                        Some("ca") => ca_chain_der.push(decode_cert_b64(trimmed)?),
                        _ => {}
                    }
                }
            }
            Ok(XmlEvent::End(_)) => current = None,
            Ok(XmlEvent::Eof) => break,
            Err(err) => return Err(MartiError::Parse(err.to_string())),
            _ => {}
        }
        buf.clear();
    }

    let signed_cert_der = signed_cert_der
        .ok_or_else(|| MartiError::Parse("missing `<signedCert>` element".into()))?;
    Ok(SignedCertificate {
        signed_cert_der,
        ca_chain_der,
    })
}

fn decode_cert_b64(raw: &str) -> Result<Vec<u8>, MartiError> {
    let stripped: String = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();
    STANDARD
        .decode(stripped)
        .map_err(|err| MartiError::Base64(err.to_string()))
}

fn attr(node: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    node.try_get_attribute(name)
        .ok()
        .flatten()
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(std::borrow::Cow::into_owned)
}

/// Async Marti REST enrollment client.
#[derive(Debug, Clone)]
pub struct MartiClient {
    base_url: String,
    auth: Auth,
    http: reqwest::Client,
}

impl MartiClient {
    /// Create a Marti client with a default `reqwest::Client`.
    ///
    /// `base_url` should include `/Marti` (for example `https://takserver.example:8446/Marti`).
    #[must_use]
    pub fn new(base_url: impl Into<String>, auth: Auth) -> Self {
        Self::with_http_client(base_url, auth, reqwest::Client::new())
    }

    /// Create a Marti client using a caller-configured `reqwest::Client` (e.g., custom CA).
    #[must_use]
    pub fn with_http_client(
        base_url: impl Into<String>,
        auth: Auth,
        http: reqwest::Client,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            auth,
            http,
        }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth {
            Auth::Basic { username, password } => req.basic_auth(username, Some(password)),
            Auth::Bearer(token) => req.bearer_auth(token),
        }
    }

    /// Fetch the server's certificate subject template (`GET /Marti/api/tls/config`).
    ///
    /// # Errors
    /// Returns [`MartiError`] on transport, HTTP status, or XML parse failure.
    pub async fn tls_config(&self) -> Result<CertificateConfig, MartiError> {
        let url = format!("{}/api/tls/config", self.base_url);
        let resp = self
            .apply_auth(self.http.get(url).header("Accept", "application/xml"))
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(MartiError::Status {
                status: status.as_u16(),
                body,
            });
        }
        parse_certificate_config_xml(&body)
    }

    /// Submit a PKCS#10 CSR for signing (`POST /Marti/api/tls/signClient/v2`).
    ///
    /// # Errors
    /// Returns [`MartiError`] on transport, HTTP status, or response parse failure.
    pub async fn sign_client_v2(
        &self,
        csr_pem_or_b64: &str,
        client_uid: &str,
        version: Option<&str>,
        format: EnrollmentFormat,
    ) -> Result<SignedCertificate, MartiError> {
        let url = format!("{}/api/tls/signClient/v2", self.base_url);
        let accept = match format {
            EnrollmentFormat::Json => "application/json",
            EnrollmentFormat::Xml => "application/xml",
        };
        let mut query = vec![("clientUid", client_uid)];
        if let Some(ver) = version {
            query.push(("version", ver));
        }
        let resp = self
            .apply_auth(
                self.http
                    .post(url)
                    .query(&query)
                    .header("Accept", accept)
                    .header("Content-Type", "text/plain")
                    .body(csr_pem_or_b64.to_owned()),
            )
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(MartiError::Status {
                status: status.as_u16(),
                body,
            });
        }
        match format {
            EnrollmentFormat::Json => parse_sign_client_json(&body),
            EnrollmentFormat::Xml => parse_sign_client_xml(&body),
        }
    }
}
