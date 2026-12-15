use crate::{CotRouter, ServerStore};
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use otak_proto::{ProtocolVersion, StreamDecoder, stream_encode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

/// Configuration for TAK-compatible web authentication (`POST /oauth/token`) and
/// the binary TAK v1 WebSocket stream (`GET /takproto/1`).
#[derive(Debug, Clone)]
pub struct WebAuthConfig {
    /// Explicit opt-in required to enable `POST /oauth/token` password grant.
    /// Defaults to `false` (disabled) per ADR-0012.
    pub allow_password_grant: bool,
    /// HMAC-SHA256 signing secret for HS256 JWT tokens.
    pub jwt_secret: Vec<u8>,
    /// Access token lifetime in seconds (default 12 hours).
    pub token_ttl_secs: u64,
    /// Exact allowed `Origin` values for WebSocket upgrades to `/takproto/1`.
    pub allowed_origins: Vec<String>,
    /// Whether the `access_token` cookie sets the `Secure` attribute.
    pub secure_cookie: bool,
}

impl Default for WebAuthConfig {
    fn default() -> Self {
        Self {
            allow_password_grant: false,
            jwt_secret: b"otak-dev-secret-change-me".to_vec(),
            token_ttl_secs: 43_200,
            allowed_origins: vec!["https://localhost:8443".into()],
            secure_cookie: true,
        }
    }
}

/// JWT claims embedded in TAK-compatible web access tokens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenClaims {
    pub sub: String,
    pub groups: Vec<String>,
    pub iat: u64,
    pub exp: u64,
}

/// JSON body returned by `POST /oauth/token`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: u64,
}

#[derive(Clone)]
struct WebAuthState {
    config: WebAuthConfig,
    store: ServerStore,
    router: CotRouter,
}

/// Build an Axum router serving:
/// - `POST /oauth/token` (opt-in `OAuth2` password/refresh grant, returns JSON + `access_token` cookie)
/// - `GET /takproto/1` (origin-checked, JWT-authenticated binary TAK v1 WebSocket stream)
pub fn web_auth_router(config: WebAuthConfig, store: ServerStore, router: CotRouter) -> Router {
    let state = WebAuthState {
        config,
        store,
        router,
    };
    Router::new()
        .route("/oauth/token", post(oauth_token))
        .route("/takproto/1", get(takproto_ws))
        .with_state(state)
}

/// Sign `claims` as a compact HS256 JWT.
#[must_use]
pub fn sign_jwt(claims: &TokenClaims, secret: &[u8]) -> String {
    let header_b64 = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload_json = serde_json::to_vec(claims).unwrap_or_default();
    let payload_b64 = URL_SAFE_NO_PAD.encode(payload_json);
    let signing_input = format!("{header_b64}.{payload_b64}");
    let sig = hmac_sha256(secret, signing_input.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig);
    format!("{signing_input}.{sig_b64}")
}

/// Verify an HS256 JWT signature (constant-time) and expiration timestamp.
#[must_use]
pub fn verify_jwt(token: &str, secret: &[u8], now_secs: u64) -> Option<TokenClaims> {
    let mut parts = token.split('.');
    let header_b64 = parts.next()?;
    let payload_b64 = parts.next()?;
    let sig_b64 = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let signing_input = format!("{header_b64}.{payload_b64}");
    let expected = hmac_sha256(secret, signing_input.as_bytes());
    let provided = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    if !bool::from(expected.as_slice().ct_eq(provided.as_slice())) {
        return None;
    }
    let payload_bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let claims: TokenClaims = serde_json::from_slice(&payload_bytes).ok()?;
    if claims.exp <= now_secs {
        return None;
    }
    Some(claims)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn parse_form_urlencoded(body: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for pair in body.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            out.insert(percent_decode(k), percent_decode(v));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(val) = u8::from_str_radix(hex, 16)
                {
                    out.push(val);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn oauth_token(
    State(state): State<WebAuthState>,
    body: String,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    if !state.config.allow_password_grant {
        return Err((
            StatusCode::FORBIDDEN,
            "OAuth2 password grant is disabled; set allow_password_grant = true to opt in".into(),
        ));
    }
    let form = parse_form_urlencoded(&body);
    let grant_type = form.get("grant_type").map_or("", String::as_str);
    let now = now_unix_secs();

    let (sub, groups) = match grant_type {
        "password" => {
            let username = form.get("username").map_or("", String::as_str);
            let password = form.get("password").map_or("", String::as_str);
            let user = state
                .store
                .authenticate_user(username, password)
                .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "storage error".into()))?
                .ok_or_else(|| (StatusCode::UNAUTHORIZED, "invalid credentials".into()))?;
            (user.username, user.groups)
        }
        "refresh_token" => {
            let refresh = form.get("refresh_token").map_or("", String::as_str);
            let claims = verify_jwt(refresh, &state.config.jwt_secret, now)
                .ok_or_else(|| (StatusCode::UNAUTHORIZED, "invalid refresh_token".into()))?;
            (claims.sub, claims.groups)
        }
        _ => {
            return Err((StatusCode::BAD_REQUEST, "unsupported grant_type".into()));
        }
    };

    let claims = TokenClaims {
        sub,
        groups,
        iat: now,
        exp: now.saturating_add(state.config.token_ttl_secs),
    };
    let jwt = sign_jwt(&claims, &state.config.jwt_secret);
    let cookie = if state.config.secure_cookie {
        format!("access_token={jwt}; HttpOnly; Secure; SameSite=Strict; Path=/")
    } else {
        format!("access_token={jwt}; HttpOnly; SameSite=Strict; Path=/")
    };
    let resp = TokenResponse {
        access_token: jwt,
        token_type: "bearer".into(),
        expires_in: state.config.token_ttl_secs,
    };
    Ok(([(header::SET_COOKIE, cookie)], axum::Json(resp)))
}

fn extract_token(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        && let Some(token) = auth.strip_prefix("Bearer ")
    {
        return Some(token.trim().to_owned());
    }
    let cookie_hdr = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_hdr.split(';') {
        if let Some(val) = part.trim().strip_prefix("access_token=") {
            return Some(val.trim().to_owned());
        }
    }
    None
}

async fn takproto_ws(
    State(state): State<WebAuthState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    // Enforce strict Origin allow-list to mitigate Cross-Site WebSocket Hijacking (CSWSH).
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if origin.is_empty() || !state.config.allowed_origins.iter().any(|o| o == origin) {
        return Err((StatusCode::FORBIDDEN, "disallowed Origin".into()));
    }

    let token = extract_token(&headers)
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "missing access token".into()))?;
    let claims = verify_jwt(&token, &state.config.jwt_secret, now_unix_secs())
        .ok_or_else(|| (StatusCode::UNAUTHORIZED, "invalid or expired token".into()))?;

    let router = state.router.clone();
    let groups = if claims.groups.is_empty() {
        vec!["__ANON__".into()]
    } else {
        claims.groups
    };
    Ok(ws.on_upgrade(move |socket| drive_ws(socket, router, groups)))
}

async fn drive_ws(mut socket: WebSocket, router: CotRouter, groups: Vec<String>) {
    let (id, mut rx) = router.register(groups);
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);

    loop {
        tokio::select! {
            inbound = socket.recv() => {
                match inbound {
                    Some(Ok(Message::Binary(bytes))) => {
                        decoder.push(&bytes);
                        while let Some(res) = decoder.next() {
                            if let Ok(payload) = res {
                                let _ = router.route_from(id, payload.event());
                            }
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            outbound = rx.recv() => {
                match outbound {
                    Some(event) => {
                        if let Ok(frame) = stream_encode(&event, ProtocolVersion::V1)
                            && socket.send(Message::Binary(frame.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    None => break,
                }
            }
        }
    }
    router.unregister(id);
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}
