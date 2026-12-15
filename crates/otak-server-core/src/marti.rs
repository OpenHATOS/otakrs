use crate::{GroupDirection, ServerStore};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use otak_cot::{CotTime, Detail, Element, Event, Point};
use otak_datapkg::DataPackage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Standard TAK Server JSON envelope (`ApiResponse`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub version: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: T,
    #[serde(rename = "nodeId")]
    pub node_id: String,
}

/// Payload for `GET /Marti/api/version/config`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerVersionConfig {
    pub version: String,
    pub api: String,
    pub hostname: String,
}

/// Payload for `GET /Marti/api/version/info`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerVersionInfo {
    pub version: String,
    pub api: String,
    pub hostname: String,
    pub implementation: String,
}

/// Contact / endpoint entry returned by `GET /Marti/api/clientEndPoints`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClientEndpointDto {
    pub callsign: String,
    pub uid: String,
    pub username: String,
    pub team: String,
    pub role: String,
    pub last_event_time: String,
    pub last_status: String,
    pub groups: String,
}

/// Bare contact entry returned by `GET /Marti/api/contacts/all`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionLiteDto {
    pub filter_groups: Vec<String>,
    pub notes: String,
    pub callsign: String,
    pub team: String,
    pub role: String,
    pub takv: String,
    pub uid: String,
}

/// Group entry returned by `GET /Marti/api/groups/all`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GroupDto {
    pub name: String,
    pub direction: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub bitpos: u32,
    pub active: bool,
}

/// Configuration for the Marti REST MVP service.
#[derive(Debug, Clone)]
pub struct MartiServiceConfig {
    pub version: String,
    pub api_level: String,
    pub hostname: String,
    pub node_id: String,
    pub public_base_url: String,
}

impl Default for MartiServiceConfig {
    fn default() -> Self {
        Self {
            version: format!("otak-server {}", env!("CARGO_PKG_VERSION")),
            api_level: "3".into(),
            hostname: "localhost".into(),
            node_id: "otak-node-1".into(),
            public_base_url: "https://localhost:8443".into(),
        }
    }
}

/// Shared state backing the Marti MVP router (contacts + uploaded data packages).
#[derive(Clone)]
pub struct MartiState {
    config: MartiServiceConfig,
    store: ServerStore,
    endpoints: Arc<RwLock<Vec<ClientEndpointDto>>>,
    packages_by_hash: Arc<RwLock<HashMap<String, Vec<u8>>>>,
    hash_by_uid: Arc<RwLock<HashMap<String, String>>>,
}

impl MartiState {
    /// Construct a new Marti state backed by `store`.
    #[must_use]
    pub fn new(config: MartiServiceConfig, store: ServerStore) -> Self {
        Self {
            config,
            store,
            endpoints: Arc::new(RwLock::new(Vec::new())),
            packages_by_hash: Arc::new(RwLock::new(HashMap::new())),
            hash_by_uid: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Record or update a seen client endpoint for `/api/clientEndPoints` and `/api/contacts/all`.
    pub fn upsert_endpoint(&self, endpoint: ClientEndpointDto) {
        if let Ok(mut list) = self.endpoints.write() {
            if let Some(existing) = list.iter_mut().find(|e| e.uid == endpoint.uid) {
                *existing = endpoint;
            } else {
                list.push(endpoint);
            }
        }
    }
}

/// Build an Axum router serving the Marti MVP endpoints:
/// - `GET /Marti/api/version`, `/Marti/api/version/config`, `/Marti/api/version/info`
/// - `GET /Marti/api/clientEndPoints`, `/Marti/api/contacts/all`, `/Marti/api/groups/all`
/// - `POST /Marti/sync/missionupload` (rejects `PUT` with 405), `GET /Marti/sync/missionquery`, `GET /Marti/sync/content`
pub fn marti_router(state: MartiState) -> Router {
    Router::new()
        .route("/Marti/api/version", get(get_version))
        .route("/Marti/api/version/config", get(get_version_config))
        .route("/Marti/api/version/info", get(get_version_info))
        .route("/Marti/api/clientEndPoints", get(get_client_endpoints))
        .route("/Marti/api/contacts/all", get(get_contacts_all))
        .route("/Marti/api/groups/all", get(get_groups_all))
        .route(
            "/Marti/sync/missionupload",
            post(mission_upload).put(mission_upload_put_rejected),
        )
        .route("/Marti/sync/missionquery", get(mission_query))
        .route("/Marti/sync/content", get(sync_content))
        .with_state(state)
}

async fn get_version(State(state): State<MartiState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        state.config.version.clone(),
    )
}

async fn get_version_config(State(state): State<MartiState>) -> impl IntoResponse {
    axum::Json(ApiResponse {
        version: state.config.api_level.clone(),
        kind: "ServerConfig".into(),
        data: ServerVersionConfig {
            version: state.config.version.clone(),
            api: state.config.api_level.clone(),
            hostname: state.config.hostname.clone(),
        },
        node_id: state.config.node_id.clone(),
    })
}

async fn get_version_info(State(state): State<MartiState>) -> impl IntoResponse {
    axum::Json(ApiResponse {
        version: state.config.api_level.clone(),
        kind: "ServerVersionInfo".into(),
        data: ServerVersionInfo {
            version: state.config.version.clone(),
            api: state.config.api_level.clone(),
            hostname: state.config.hostname.clone(),
            implementation: "otakrs".into(),
        },
        node_id: state.config.node_id.clone(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientEndpointsQuery {
    #[serde(default)]
    show_currently_connected_clients: bool,
    group: Option<String>,
}

async fn get_client_endpoints(
    State(state): State<MartiState>,
    Query(query): Query<ClientEndpointsQuery>,
) -> impl IntoResponse {
    let mut items = state
        .endpoints
        .read()
        .map(|list| list.clone())
        .unwrap_or_default();
    if query.show_currently_connected_clients {
        items.retain(|e| e.last_status == "Connected");
    }
    if let Some(group) = query.group.as_deref() {
        items.retain(|e| e.groups.split(',').any(|g| g.trim() == group));
    }
    axum::Json(ApiResponse {
        version: state.config.api_level.clone(),
        kind: "com.bbn.marti.remote.ClientEndpoint".into(),
        data: items,
        node_id: state.config.node_id.clone(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContactsQuery {
    sort_by: Option<String>,
    direction: Option<String>,
}

async fn get_contacts_all(
    State(state): State<MartiState>,
    Query(query): Query<ContactsQuery>,
) -> impl IntoResponse {
    let mut items: Vec<SubscriptionLiteDto> = state
        .endpoints
        .read()
        .map(|list| {
            list.iter()
                .filter(|e| e.last_status == "Connected")
                .map(|e| SubscriptionLiteDto {
                    filter_groups: e
                        .groups
                        .split(',')
                        .map(|g| g.trim().to_owned())
                        .filter(|g| !g.is_empty())
                        .collect(),
                    notes: String::new(),
                    callsign: e.callsign.clone(),
                    team: e.team.clone(),
                    role: e.role.clone(),
                    takv: "otakrs".into(),
                    uid: e.uid.clone(),
                })
                .collect()
        })
        .unwrap_or_default();

    let by_uid = query
        .sort_by
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("UID"));
    items.sort_by(|a, b| {
        if by_uid {
            a.uid.cmp(&b.uid)
        } else {
            a.callsign.cmp(&b.callsign)
        }
    });
    if query
        .direction
        .as_deref()
        .is_some_and(|d| d.eq_ignore_ascii_case("DESCENDING"))
    {
        items.reverse();
    }
    // Per marti-api.yaml, /api/contacts/all returns a bare JSON array without ApiResponse.
    axum::Json(items)
}

async fn get_groups_all(State(state): State<MartiState>) -> Result<impl IntoResponse, StatusCode> {
    let groups = state
        .store
        .list_groups()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut dtos = Vec::new();
    for (idx, group) in groups.into_iter().enumerate() {
        let bitpos = u32::try_from(idx).unwrap_or(u32::MAX);
        match group.direction {
            GroupDirection::In => dtos.push(GroupDto {
                name: group.name,
                direction: "IN".into(),
                kind: "SYSTEM".into(),
                bitpos,
                active: group.active,
            }),
            GroupDirection::Out => dtos.push(GroupDto {
                name: group.name,
                direction: "OUT".into(),
                kind: "SYSTEM".into(),
                bitpos,
                active: group.active,
            }),
            GroupDirection::Both => {
                dtos.push(GroupDto {
                    name: group.name.clone(),
                    direction: "IN".into(),
                    kind: "SYSTEM".into(),
                    bitpos,
                    active: group.active,
                });
                dtos.push(GroupDto {
                    name: group.name,
                    direction: "OUT".into(),
                    kind: "SYSTEM".into(),
                    bitpos,
                    active: group.active,
                });
            }
        }
    }
    Ok(axum::Json(ApiResponse {
        version: state.config.api_level.clone(),
        kind: "com.bbn.marti.remote.groups.Group".into(),
        data: dtos,
        node_id: state.config.node_id.clone(),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MissionUploadQuery {
    hash: String,
    #[allow(dead_code)]
    filename: String,
    #[allow(dead_code)]
    creator_uid: String,
}

async fn mission_upload_put_rejected() -> impl IntoResponse {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        "HTTP Put is not supported. Use HTTP POST instead",
    )
}

async fn mission_upload(
    State(state): State<MartiState>,
    Query(query): Query<MissionUploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let payload = extract_upload_payload(&headers, &body)
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "missing assetfile payload".into()))?;
    let digest = sha256_hex(payload);
    if !digest.eq_ignore_ascii_case(&query.hash) {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("hash mismatch: expected {}, got {digest}", query.hash),
        ));
    }
    let pkg = DataPackage::read_zip(payload).map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid data package: {err}"),
        )
    })?;
    let hash_lower = digest.to_lowercase();
    let uid = pkg.manifest.uid;
    if let Ok(mut by_hash) = state.packages_by_hash.write() {
        by_hash.insert(hash_lower.clone(), payload.to_vec());
    }
    if let Ok(mut by_uid) = state.hash_by_uid.write() {
        by_uid.insert(uid, hash_lower.clone());
    }
    let url = format!(
        "{}/Marti/sync/content?hash={hash_lower}",
        state.config.public_base_url.trim_end_matches('/')
    );
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], url))
}

#[derive(Deserialize)]
struct HashQuery {
    hash: String,
}

async fn mission_query(
    State(state): State<MartiState>,
    Query(query): Query<HashQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let hash_lower = query.hash.to_lowercase();
    let exists = state
        .packages_by_hash
        .read()
        .is_ok_and(|map| map.contains_key(&hash_lower));
    if !exists {
        return Err(StatusCode::NOT_FOUND);
    }
    let url = format!(
        "{}/Marti/sync/content?hash={hash_lower}",
        state.config.public_base_url.trim_end_matches('/')
    );
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], url))
}

#[derive(Deserialize)]
struct ContentQuery {
    hash: Option<String>,
    uid: Option<String>,
}

async fn sync_content(
    State(state): State<MartiState>,
    Query(query): Query<ContentQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let resolved_hash = if let Some(h) = query.hash {
        Some(h.to_lowercase())
    } else if let Some(uid) = query.uid {
        state
            .hash_by_uid
            .read()
            .ok()
            .and_then(|map| map.get(&uid).cloned())
    } else {
        None
    }
    .ok_or(StatusCode::NOT_FOUND)?;

    let bytes = state
        .packages_by_hash
        .read()
        .ok()
        .and_then(|map| map.get(&resolved_hash).cloned())
        .ok_or(StatusCode::NOT_FOUND)?;

    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], bytes))
}

/// Parameters for constructing a TAK `b-f-t-r` fileshare announcement event.
#[derive(Debug, Clone, Copy)]
pub struct FileshareAnnouncement<'a> {
    pub event_uid: &'a str,
    pub sender_uid: &'a str,
    pub sender_callsign: &'a str,
    pub filename: &'a str,
    pub sha256_hex: &'a str,
    pub size_bytes: usize,
    pub sender_url: &'a str,
    pub now: CotTime,
}

/// Build a TAK `b-f-t-r` fileshare announcement `CoT` event pointing recipients to a Marti download URL.
#[must_use]
pub fn fileshare_event(info: &FileshareAnnouncement<'_>) -> Event {
    let stale = CotTime::from_unix_ms(info.now.unix_ms() + 300_000).unwrap_or(info.now);
    let element = Element {
        name: "fileshare".into(),
        attrs: vec![
            ("filename".into(), info.filename.into()),
            ("senderUrl".into(), info.sender_url.into()),
            ("sizeInBytes".into(), info.size_bytes.to_string()),
            ("sha256".into(), info.sha256_hex.into()),
            ("senderUid".into(), info.sender_uid.into()),
            ("senderCallsign".into(), info.sender_callsign.into()),
            ("name".into(), info.filename.into()),
        ],
        inner_xml: String::new(),
    };
    Event {
        version: "2.0".into(),
        uid: info.event_uid.into(),
        cot_type: "b-f-t-r".into(),
        how: "h-e".into(),
        time: info.now,
        start: info.now,
        stale,
        point: Point {
            lat: 0.0,
            lon: 0.0,
            hae: 0.0,
            ce: 9_999_999.0,
            le: 9_999_999.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail {
            elements: vec![element],
        },
    }
}

/// Compute lowercase hex SHA-256 of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn extract_upload_payload<'a>(headers: &HeaderMap, body: &'a [u8]) -> Option<&'a [u8]> {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !content_type.starts_with("multipart/form-data") {
        return (!body.is_empty()).then_some(body);
    }
    let boundary = content_type.split(';').find_map(|part| {
        let trimmed = part.trim();
        trimmed
            .strip_prefix("boundary=")
            .map(|b| b.trim_matches('"'))
    })?;
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let mut pos = 0;
    while let Some(start) = find_subslice(&body[pos..], delim_bytes) {
        let part_start = pos + start + delim_bytes.len();
        if body[part_start..].starts_with(b"--") {
            break;
        }
        let header_start = if body[part_start..].starts_with(b"\r\n") {
            part_start + 2
        } else {
            part_start
        };
        let Some(header_end_rel) = find_subslice(&body[header_start..], b"\r\n\r\n") else {
            break;
        };
        let headers_slice = &body[header_start..header_start + header_end_rel];
        let data_start = header_start + header_end_rel + 4;
        let next_delim_rel = find_subslice(&body[data_start..], delim_bytes)?;
        let mut data_end = data_start + next_delim_rel;
        if data_end >= 2 && &body[data_end - 2..data_end] == b"\r\n" {
            data_end -= 2;
        }
        let headers_str = String::from_utf8_lossy(headers_slice);
        if headers_str.contains("name=\"assetfile\"") {
            return Some(&body[data_start..data_end]);
        }
        pos = data_start + next_delim_rel;
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
