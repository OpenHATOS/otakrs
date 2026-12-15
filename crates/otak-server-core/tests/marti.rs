use otak_cot::{CotTime, Event};
use otak_datapkg::{ContentEntry, DataPackage, Manifest};
use otak_server_core::{
    ClientEndpointDto, FileshareAnnouncement, Group, GroupDirection, MartiServiceConfig,
    MartiState, ServerStore, fileshare_event, marti_router, sha256_hex,
};
use serde_json::Value;
use std::net::SocketAddr;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

async fn spawn_marti() -> (TempDir, MartiState, SocketAddr, JoinHandle<()>) {
    let dir = TempDir::new().expect("tempdir");
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    store
        .upsert_group(&Group {
            name: "__ANON__".into(),
            direction: GroupDirection::Both,
            active: true,
        })
        .expect("anon group");
    store
        .upsert_group(&Group {
            name: "alpha".into(),
            direction: GroupDirection::Both,
            active: true,
        })
        .expect("group");

    let state = MartiState::new(
        MartiServiceConfig {
            version: "otak-server 0.1.0".into(),
            api_level: "3".into(),
            hostname: "tak.example".into(),
            node_id: "node-42".into(),
            public_base_url: "https://tak.example:8443".into(),
        },
        store,
    );
    state.upsert_endpoint(ClientEndpointDto {
        callsign: "ALPHA-1".into(),
        uid: "UID-A1".into(),
        username: "alice".into(),
        team: "Cyan".into(),
        role: "Team Member".into(),
        last_event_time: "2026-01-01T00:00:00Z".into(),
        last_status: "Connected".into(),
        groups: "__ANON__, alpha".into(),
    });
    state.upsert_endpoint(ClientEndpointDto {
        callsign: "BRAVO-2".into(),
        uid: "UID-B2".into(),
        username: "bob".into(),
        team: "Yellow".into(),
        role: "Team Lead".into(),
        last_event_time: "2026-01-01T00:00:00Z".into(),
        last_status: "Disconnected".into(),
        groups: "bravo".into(),
    });

    let app = marti_router(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    (dir, state, addr, handle)
}

#[tokio::test]
async fn version_contacts_and_groups_match_marti_contract() {
    let (_dir, _state, addr, handle) = spawn_marti().await;
    let http = reqwest::Client::new();
    let base = format!("http://{addr}/Marti");

    // 1. /api/version -> text/plain
    let v = http
        .get(format!("{base}/api/version"))
        .send()
        .await
        .expect("version");
    assert_eq!(v.status(), 200);
    assert_eq!(v.text().await.expect("body"), "otak-server 0.1.0");

    // 2. /api/version/config -> ApiResponse<ServerConfig>
    let cfg: Value = http
        .get(format!("{base}/api/version/config"))
        .send()
        .await
        .expect("config")
        .json()
        .await
        .expect("json");
    assert_eq!(cfg["version"], "3");
    assert_eq!(cfg["type"], "ServerConfig");
    assert_eq!(cfg["data"]["api"], "3");
    assert_eq!(cfg["data"]["hostname"], "tak.example");
    assert_eq!(cfg["nodeId"], "node-42");

    // 3. /api/version/info -> ApiResponse
    let info: Value = http
        .get(format!("{base}/api/version/info"))
        .send()
        .await
        .expect("info")
        .json()
        .await
        .expect("json");
    assert_eq!(info["type"], "ServerVersionInfo");
    assert_eq!(info["data"]["implementation"], "otakrs");

    // 4. /api/clientEndPoints filtering
    let eps: Value = http
        .get(format!(
            "{base}/api/clientEndPoints?showCurrentlyConnectedClients=true&group=alpha"
        ))
        .send()
        .await
        .expect("eps")
        .json()
        .await
        .expect("json");
    assert_eq!(eps["data"].as_array().expect("arr").len(), 1);
    assert_eq!(eps["data"][0]["callsign"], "ALPHA-1");

    // 5. /api/contacts/all -> bare JSON array (no ApiResponse wrapper)
    let contacts: Value = http
        .get(format!("{base}/api/contacts/all"))
        .send()
        .await
        .expect("contacts")
        .json()
        .await
        .expect("json");
    let arr = contacts.as_array().expect("bare array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["uid"], "UID-A1");

    // 6. /api/groups/all
    let groups: Value = http
        .get(format!("{base}/api/groups/all"))
        .send()
        .await
        .expect("groups")
        .json()
        .await
        .expect("json");
    let g_arr = groups["data"].as_array().expect("groups arr");
    assert!(g_arr.iter().any(|g| g["name"] == "__ANON__"));
    assert!(
        g_arr
            .iter()
            .any(|g| g["name"] == "alpha" && g["direction"] == "IN")
    );
    assert!(
        g_arr
            .iter()
            .any(|g| g["name"] == "alpha" && g["direction"] == "OUT")
    );

    handle.abort();
}

#[tokio::test]
async fn data_package_upload_query_content_and_fileshare_cot() {
    let (_dir, _state, addr, handle) = spawn_marti().await;
    let http = reqwest::Client::new();
    let base = format!("http://{addr}/Marti");

    let pkg = DataPackage {
        manifest: Manifest {
            uid: "pkg-mission-1".into(),
            name: "Mission Alpha".into(),
            on_receive_delete: false,
            contents: vec![ContentEntry {
                zip_entry: "notes.txt".into(),
                ignore: false,
            }],
        },
        files: vec![("notes.txt".into(), b"hello mission".to_vec())],
    };
    let zip_bytes = pkg.write_zip().expect("write zip");
    let hash = sha256_hex(&zip_bytes);

    // PUT is explicitly rejected per TAK Server behavior
    let put_resp = http
        .put(format!(
            "{base}/sync/missionupload?hash={hash}&filename=mission.zip&creatorUid=UID-A1"
        ))
        .send()
        .await
        .expect("put");
    assert_eq!(put_resp.status(), 405);
    assert!(
        put_resp
            .text()
            .await
            .expect("txt")
            .contains("Use HTTP POST")
    );

    // Query before upload -> 404
    let q_miss = http
        .get(format!("{base}/sync/missionquery?hash={hash}"))
        .send()
        .await
        .expect("q_miss");
    assert_eq!(q_miss.status(), 404);

    // Multipart upload -> 200 download URL
    let boundary = "----OtakTestBoundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"assetfile\"; filename=\"mission.zip\"\r\nContent-Type: application/zip\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&zip_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let up = http
        .post(format!(
            "{base}/sync/missionupload?hash={hash}&filename=mission.zip&creatorUid=UID-A1"
        ))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .expect("upload");
    assert_eq!(up.status(), 200);
    let download_url = up.text().await.expect("url");
    assert_eq!(
        download_url,
        format!("https://tak.example:8443/Marti/sync/content?hash={hash}")
    );

    // Query after upload -> 200
    let q_hit = http
        .get(format!("{base}/sync/missionquery?hash={hash}"))
        .send()
        .await
        .expect("q_hit");
    assert_eq!(q_hit.status(), 200);
    assert_eq!(q_hit.text().await.expect("hit url"), download_url);

    // Download by hash and by uid
    let by_hash = http
        .get(format!("{base}/sync/content?hash={hash}"))
        .send()
        .await
        .expect("by_hash")
        .bytes()
        .await
        .expect("bytes");
    assert_eq!(by_hash.as_ref(), zip_bytes.as_slice());

    let by_uid = http
        .get(format!("{base}/sync/content?uid=pkg-mission-1"))
        .send()
        .await
        .expect("by_uid")
        .bytes()
        .await
        .expect("bytes");
    assert_eq!(by_uid.as_ref(), zip_bytes.as_slice());

    handle.abort();
}

#[test]
fn fileshare_cot_event_round_trips_xml() {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("time");
    let hash = sha256_hex(b"sample");
    let download_url = format!("https://tak.example:8443/Marti/sync/content?hash={hash}");
    let ev = fileshare_event(&FileshareAnnouncement {
        event_uid: "FILESHARE-1",
        sender_uid: "UID-A1",
        sender_callsign: "ALPHA-1",
        filename: "mission.zip",
        sha256_hex: &hash,
        size_bytes: 6,
        sender_url: &download_url,
        now,
    });
    let xml = ev.to_xml();
    let parsed = Event::from_xml(&xml).expect("from_xml");
    assert_eq!(parsed.cot_type, "b-f-t-r");
    assert!(xml.contains("fileshare"));
    assert!(xml.contains(&hash));
}
