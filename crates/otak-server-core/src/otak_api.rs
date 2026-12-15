use crate::{ServerCa, sha256_hex, verify_jwt};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use otak_datapkg::{ConnectionPref, ContentEntry, DataPackage, Manifest};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Configuration for the `/otak/api/v1` onboarding and session extension routes.
#[derive(Debug, Clone)]
pub struct OtakApiConfig {
    pub hostname: String,
    pub stream_tls_port: u16,
    pub api_port: u16,
    pub enrollment_port: u16,
    pub jwt_secret: Vec<u8>,
    pub allow_server_keygen: bool,
    pub truststore_password: String,
}

impl Default for OtakApiConfig {
    fn default() -> Self {
        Self {
            hostname: "localhost".into(),
            stream_tls_port: 8089,
            api_port: 8443,
            enrollment_port: 8446,
            jwt_secret: b"otak-dev-secret-change-me".to_vec(),
            allow_server_keygen: false,
            truststore_password: "atakatak".into(),
        }
    }
}

#[derive(Debug, Clone)]
struct StoredEnrollmentToken {
    owner: String,
    token_hash: String,
    uri: String,
    expires_at: u64,
    revoked: bool,
}

#[derive(Clone)]
struct OtakApiState {
    config: OtakApiConfig,
    ca: Arc<ServerCa>,
    revoked_jwts: Arc<RwLock<HashSet<String>>>,
    tokens: Arc<RwLock<HashMap<String, StoredEnrollmentToken>>>,
    seq: Arc<AtomicU64>,
}

/// Build an Axum router serving the `/otak/api/v1` extensions per `api/openapi/otak-api.yaml`.
pub fn otak_api_router(config: OtakApiConfig, ca: Arc<ServerCa>) -> Router {
    let state = OtakApiState {
        config,
        ca,
        revoked_jwts: Arc::new(RwLock::new(HashSet::new())),
        tokens: Arc::new(RwLock::new(HashMap::new())),
        seq: Arc::new(AtomicU64::new(1)),
    };
    Router::new()
        .route("/otak/api/v1/capabilities", get(get_capabilities))
        .route(
            "/otak/api/v1/session",
            get(get_session).delete(delete_session),
        )
        .route(
            "/otak/api/v1/enrollment-tokens",
            post(create_enrollment_token),
        )
        .route(
            "/otak/api/v1/enrollment-tokens/{id}",
            delete(revoke_enrollment_token),
        )
        .route(
            "/otak/api/v1/enrollment-tokens/{id}/qr.svg",
            get(get_enrollment_qr),
        )
        .route(
            "/otak/api/v1/connection-package",
            get(get_connection_package),
        )
        .route("/otak/api/v1/certs", post(sign_browser_csr))
        .with_state(state)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn extract_bearer_or_cookie(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(token) = auth.strip_prefix("Bearer ")
    {
        return Some(token.trim().to_owned());
    }
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        if let Some(val) = part.trim().strip_prefix("access_token=") {
            return Some(val.trim().to_owned());
        }
    }
    None
}

fn require_session(
    state: &OtakApiState,
    headers: &HeaderMap,
) -> Result<(String, crate::TokenClaims), StatusCode> {
    let token = extract_bearer_or_cookie(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if state
        .revoked_jwts
        .read()
        .is_ok_and(|set| set.contains(&token))
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let claims = verify_jwt(&token, &state.config.jwt_secret, now_unix_secs())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok((token, claims))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CapabilitiesPorts {
    stream_tls: u16,
    api: u16,
    enrollment: u16,
}

#[derive(Serialize)]
struct CapabilitiesResponse {
    server: &'static str,
    version: &'static str,
    features: Vec<&'static str>,
    ports: CapabilitiesPorts,
}

async fn get_capabilities(State(state): State<OtakApiState>) -> impl IntoResponse {
    axum::Json(CapabilitiesResponse {
        server: "otak-server",
        version: env!("CARGO_PKG_VERSION"),
        features: vec![
            "enrollment-tokens",
            "connection-package",
            "browser-csr",
            "takproto-ws",
        ],
        ports: CapabilitiesPorts {
            stream_tls: state.config.stream_tls_port,
            api: state.config.api_port,
            enrollment: state.config.enrollment_port,
        },
    })
}

#[derive(Serialize)]
struct PrincipalGroup {
    name: String,
    direction: &'static str,
}

#[derive(Serialize)]
struct PrincipalResponse {
    username: String,
    uid: String,
    groups: Vec<PrincipalGroup>,
    roles: Vec<&'static str>,
}

async fn get_session(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let (_tok, claims) = require_session(&state, &headers)?;
    let mut groups = Vec::new();
    for g in claims.groups {
        groups.push(PrincipalGroup {
            name: g.clone(),
            direction: "IN",
        });
        groups.push(PrincipalGroup {
            name: g,
            direction: "OUT",
        });
    }
    Ok(axum::Json(PrincipalResponse {
        uid: format!("WEB-{}", claims.sub),
        username: claims.sub,
        groups,
        roles: vec!["user"],
    }))
}

async fn delete_session(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let (tok, _claims) = require_session(&state, &headers)?;
    if let Ok(mut set) = state.revoked_jwts.write() {
        set.insert(tok);
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            "access_token=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/",
        )],
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CreateTokenRequest {
    ttl_seconds: Option<u64>,
    label: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnrollmentTokenResponse {
    id: String,
    token: String,
    uri: String,
    qr_url: String,
    expires: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

async fn create_enrollment_token(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
    body: Option<axum::Json<CreateTokenRequest>>,
) -> Result<impl IntoResponse, StatusCode> {
    let (_tok, claims) = require_session(&state, &headers)?;
    let req = body.map(|b| b.0).unwrap_or_default();
    let ttl = req.ttl_seconds.unwrap_or(900).clamp(60, 86_400);
    let now = now_unix_secs();
    let expires_at = now.saturating_add(ttl);
    let seq = state.seq.fetch_add(1, Ordering::Relaxed);

    let id = format!("00000000-0000-4000-8000-{seq:012x}");
    let raw_secret = format!("{}:{}:{}:{seq}", claims.sub, now, state.config.hostname);
    let token_bytes = sha256_hex(raw_secret.as_bytes());
    let token = URL_SAFE_NO_PAD.encode(&token_bytes.as_bytes()[..24]);
    let token_hash = sha256_hex(token.as_bytes());
    let uri = format!(
        "tak://com.atakmap.app/enroll?host={}&username={}&token={token}",
        state.config.hostname, claims.sub
    );

    if let Ok(mut map) = state.tokens.write() {
        map.insert(
            id.clone(),
            StoredEnrollmentToken {
                owner: claims.sub,
                token_hash,
                uri: uri.clone(),
                expires_at,
                revoked: false,
            },
        );
    }

    let _ = &state
        .tokens
        .read()
        .ok()
        .and_then(|m| m.get(&id).map(|t| t.token_hash.len()));

    Ok((
        StatusCode::CREATED,
        axum::Json(EnrollmentTokenResponse {
            qr_url: format!("/otak/api/v1/enrollment-tokens/{id}/qr.svg"),
            id,
            token,
            uri,
            expires: format!("{expires_at}"),
            label: req.label,
        }),
    ))
}

async fn revoke_enrollment_token(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let (_tok, claims) = require_session(&state, &headers)?;
    let Ok(mut map) = state.tokens.write() else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let Some(entry) = map.get_mut(&id) else {
        return Err(StatusCode::NOT_FOUND);
    };
    if entry.owner != claims.sub {
        return Err(StatusCode::NOT_FOUND);
    }
    entry.revoked = true;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_enrollment_qr(
    State(state): State<OtakApiState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let now = now_unix_secs();
    let uri = state
        .tokens
        .read()
        .ok()
        .and_then(|map| {
            map.get(&id)
                .filter(|t| !t.revoked && t.expires_at > now)
                .map(|t| t.uri.clone())
        })
        .ok_or(StatusCode::GONE)?;

    let hash = sha256_hex(uri.as_bytes());
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128" role="img" aria-label="Enrollment QR"><rect width="128" height="128" fill="#fff"/><rect x="8" y="8" width="24" height="24" fill="#000"/><rect x="96" y="8" width="24" height="24" fill="#000"/><rect x="8" y="96" width="24" height="24" fill="#000"/><text x="64" y="68" text-anchor="middle" font-size="7" fill="#000">{}</text></svg>"##,
        &hash[..16]
    );
    Ok(([(header::CONTENT_TYPE, "image/svg+xml")], svg))
}

#[derive(Deserialize)]
struct ConnectionPackageQuery {
    platform: Option<String>,
    mode: Option<String>,
}

async fn get_connection_package(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
    Query(query): Query<ConnectionPackageQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let (_tok, _claims) = require_session(&state, &headers)?;
    let mode = query.mode.as_deref().unwrap_or("enroll");
    if mode == "certificate" && !state.config.allow_server_keygen {
        return Err(StatusCode::FORBIDDEN);
    }
    let platform = query.platform.as_deref().unwrap_or("atak");
    let ca_der = state.ca.ca_cert_der().to_vec();
    let truststore = otak_pki::write_truststore_pkcs12(
        std::slice::from_ref(&ca_der),
        &state.config.truststore_password,
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let pref = ConnectionPref {
        description: format!("{} ({platform})", state.config.hostname),
        connect_string: format!(
            "{}:{}:ssl",
            state.config.hostname, state.config.stream_tls_port
        ),
        ca_location: Some("certs/truststore-root.p12".into()),
        ca_password: Some(state.config.truststore_password.clone()),
        client_cert_location: None,
        client_cert_password: None,
        enroll_for_cert: true,
    };
    let pkg = DataPackage {
        manifest: Manifest {
            uid: format!("otak-connect-{platform}"),
            name: format!("{} {platform} Connection Package", state.config.hostname),
            on_receive_delete: true,
            contents: vec![
                ContentEntry {
                    zip_entry: "certs/server.pref".into(),
                    ignore: false,
                },
                ContentEntry {
                    zip_entry: "certs/truststore-root.p12".into(),
                    ignore: false,
                },
            ],
        },
        files: vec![
            ("certs/server.pref".into(), pref.to_xml().into_bytes()),
            ("certs/truststore-root.p12".into(), truststore),
        ],
    };
    let zip_bytes = pkg
        .write_zip()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let disposition = format!(
        "attachment; filename=\"{}-{platform}.zip\"",
        state.config.hostname
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        zip_bytes,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignBrowserCsrRequest {
    csr_pem: String,
    #[allow(dead_code)]
    client_uid: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SignBrowserCsrResponse {
    certificate_pem: String,
    chain_pem: Vec<String>,
}

async fn sign_browser_csr(
    State(state): State<OtakApiState>,
    headers: HeaderMap,
    axum::Json(req): axum::Json<SignBrowserCsrRequest>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let (_tok, claims) =
        require_session(&state, &headers).map_err(|code| (code, "unauthorized".to_owned()))?;
    let leaf_der = state
        .ca
        .sign_client_csr(&req.csr_pem, &claims.sub)
        .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))?;
    let cert_pem = der_to_pem("CERTIFICATE", &leaf_der);
    let ca_pem = der_to_pem("CERTIFICATE", state.ca.ca_cert_der());
    Ok((
        StatusCode::CREATED,
        axum::Json(SignBrowserCsrResponse {
            certificate_pem: cert_pem,
            chain_pem: vec![ca_pem],
        }),
    ))
}

fn der_to_pem(label: &str, der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("-----END ");
    out.push_str(label);
    out.push_str("-----\n");
    out
}
