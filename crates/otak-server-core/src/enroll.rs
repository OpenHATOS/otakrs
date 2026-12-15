use crate::{ServerCa, ServerStore, User};
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use otak_datapkg::{ConnectionPref, ContentEntry, DataPackage, Manifest};
use std::sync::Arc;

/// Configuration for the Marti port-8446 enrollment service.
#[derive(Debug, Clone)]
pub struct EnrollmentServiceConfig {
    pub organization: String,
    pub org_unit: String,
    pub validity_days: u32,
    pub stream_connect_string: String,
    pub truststore_password: String,
}

impl Default for EnrollmentServiceConfig {
    fn default() -> Self {
        Self {
            organization: "OTAK".into(),
            org_unit: "TAK".into(),
            validity_days: 365,
            stream_connect_string: "127.0.0.1:8089:ssl".into(),
            truststore_password: "atakatak".into(),
        }
    }
}

#[derive(Clone)]
struct EnrollState {
    ca: Arc<ServerCa>,
    store: ServerStore,
    config: EnrollmentServiceConfig,
}

/// Build an Axum router serving the Marti enrollment endpoints on port 8446:
/// - `GET /Marti/api/tls/config`
/// - `POST /Marti/api/tls/signClient/v2`
/// - `GET /Marti/api/tls/profile/enrollment`
pub fn enrollment_router(
    ca: Arc<ServerCa>,
    store: ServerStore,
    config: EnrollmentServiceConfig,
) -> Router {
    let state = EnrollState { ca, store, config };
    Router::new()
        .route("/Marti/api/tls/config", get(tls_config))
        .route("/Marti/api/tls/signClient/v2", post(sign_client_v2))
        .route("/Marti/api/tls/profile/enrollment", get(enrollment_profile))
        .with_state(state)
}

fn authenticate_basic(headers: &HeaderMap, store: &ServerStore) -> Result<User, StatusCode> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let decoded = STANDARD
        .decode(raw)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let (username, password) = decoded.split_once(':').ok_or(StatusCode::UNAUTHORIZED)?;
    store
        .authenticate_user(username, password)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)
}

async fn tls_config(
    State(state): State<EnrollState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let _user = authenticate_basic(&headers, &state.store)?;
    let xml = format!(
        "<certificateConfig validityDays=\"{}\"><nameEntries><nameEntry name=\"O\" value=\"{}\"/><nameEntry name=\"OU\" value=\"{}\"/></nameEntries></certificateConfig>",
        state.config.validity_days, state.config.organization, state.config.org_unit
    );
    Ok(([(header::CONTENT_TYPE, "application/xml")], xml))
}

async fn sign_client_v2(
    State(state): State<EnrollState>,
    headers: HeaderMap,
    body: String,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let user = authenticate_basic(&headers, &state.store)
        .map_err(|code| (code, "unauthorized".to_owned()))?;
    let signed_der = state
        .ca
        .sign_client_csr(&body, &user.username)
        .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))?;
    let leaf_b64 = STANDARD.encode(signed_der);
    let ca_b64 = STANDARD.encode(state.ca.ca_cert_der());
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json");
    if accept.contains("application/xml") {
        let xml = format!(
            "<enrollment><signedCert>{leaf_b64}</signedCert><ca>{ca_b64}</ca></enrollment>"
        );
        Ok(([(header::CONTENT_TYPE, "application/xml")], xml))
    } else {
        let json = serde_json::json!({
            "signedCert": leaf_b64,
            "ca0": ca_b64,
        })
        .to_string();
        Ok(([(header::CONTENT_TYPE, "application/json")], json))
    }
}

async fn enrollment_profile(
    State(state): State<EnrollState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let _user = authenticate_basic(&headers, &state.store)?;
    let ca_der = state.ca.ca_cert_der().to_vec();
    let truststore = otak_pki::write_truststore_pkcs12(
        std::slice::from_ref(&ca_der),
        &state.config.truststore_password,
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let pref = ConnectionPref {
        description: format!("{} TAK Server", state.config.organization),
        connect_string: state.config.stream_connect_string.clone(),
        ca_location: Some("certs/truststore.p12".into()),
        ca_password: Some(state.config.truststore_password.clone()),
        client_cert_location: None,
        client_cert_password: None,
        enroll_for_cert: true,
    };
    let pkg = DataPackage {
        manifest: Manifest {
            uid: "otak-enrollment-profile".into(),
            name: "OTAK Enrollment Profile".into(),
            on_receive_delete: true,
            contents: vec![
                ContentEntry {
                    zip_entry: "certs/server.pref".into(),
                    ignore: false,
                },
                ContentEntry {
                    zip_entry: "certs/truststore.p12".into(),
                    ignore: false,
                },
            ],
        },
        files: vec![
            ("certs/server.pref".into(), pref.to_xml().into_bytes()),
            ("certs/truststore.p12".into(), truststore),
        ],
    };
    let zip_bytes = pkg
        .write_zip()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(([(header::CONTENT_TYPE, "application/zip")], zip_bytes))
}
