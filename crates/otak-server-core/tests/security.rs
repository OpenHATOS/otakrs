use otak_cot::{CotTime, Detail, Event, Point};
use otak_marti::{Auth, EnrollmentFormat, MartiClient};
use otak_net::{ConnectionConfig, connect};
use otak_pki::{ClientKeyPair, KeyAlgorithm};
use otak_proto::ProtocolVersion;
use otak_server_core::{
    CotRouter, EnrollmentServiceConfig, MartiServiceConfig, MartiState, RouterConfig, ServerCa,
    ServerStore, User, enrollment_router, marti_router, sha256_hex,
};
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::timeout;

#[tokio::test]
async fn mission_upload_rejects_hash_mismatch_and_zip_slip() {
    let dir = TempDir::new().expect("tempdir");
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    let state = MartiState::new(MartiServiceConfig::default(), store);
    let app = marti_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });

    let http = reqwest::Client::new();
    let base = format!("http://{addr}/Marti");

    // 1. Tampered hash -> 400
    let resp = http
        .post(format!(
            "{base}/sync/missionupload?hash=0000000000000000000000000000000000000000000000000000000000000000&filename=bad.zip&creatorUid=U1"
        ))
        .body(b"not-matching-hash".to_vec())
        .send()
        .await
        .expect("req");
    assert_eq!(resp.status(), 400);

    // 2. Zip-slip traversal entry inside valid zip with matching SHA-256 -> 400
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("../escape.txt", opts).expect("start_file");
        zip.write_all(b"evil").expect("write");
        zip.finish().expect("finish");
    }
    let evil_zip = buf.into_inner();
    let evil_hash = sha256_hex(&evil_zip);
    let resp = http
        .post(format!(
            "{base}/sync/missionupload?hash={evil_hash}&filename=evil.zip&creatorUid=U1"
        ))
        .body(evil_zip)
        .send()
        .await
        .expect("req");
    assert_eq!(resp.status(), 400);

    server.abort();
}

#[test]
fn inactive_user_cannot_authenticate() {
    let dir = TempDir::new().expect("tempdir");
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    store
        .upsert_user(&User {
            username: "disabled".into(),
            secret: "pw".into(),
            groups: vec!["__ANON__".into()],
            active: false,
        })
        .expect("upsert");
    assert!(
        store
            .authenticate_user("disabled", "pw")
            .expect("auth")
            .is_none()
    );
}

fn sample_sa_event(uid: &str) -> Event {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: "a-f-G-U-C".into(),
        how: "m-g".into(),
        time: now,
        start: now,
        stale: CotTime::from_unix_ms(1_700_000_300_000).expect("s"),
        point: Point {
            lat: 38.9,
            lon: -77.0,
            hae: 0.0,
            ce: 5.0,
            le: 5.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail::default(),
    }
}

#[tokio::test]
async fn enrolled_identity_round_trips_pkcs12_and_streams_cot() {
    let dir = TempDir::new().expect("tempdir");
    let ca = Arc::new(
        ServerCa::generate_and_save(
            "OTAK-E2E-CA",
            "OpenHATOS",
            &dir.path().join("ca.p12"),
            "ca-secret",
        )
        .expect("ca"),
    );
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    store
        .upsert_user(&User {
            username: "alice".into(),
            secret: "alice-pw".into(),
            groups: vec!["ops".into()],
            active: true,
        })
        .expect("user");

    let enroll_app = enrollment_router(Arc::clone(&ca), store, EnrollmentServiceConfig::default());
    let enroll_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind enroll");
    let enroll_addr = enroll_listener.local_addr().expect("addr");
    let enroll_srv = tokio::spawn(async move {
        axum::serve(enroll_listener, enroll_app)
            .await
            .expect("serve enroll");
    });

    let client = MartiClient::new(
        format!("http://{enroll_addr}/Marti"),
        Auth::Basic {
            username: "alice".into(),
            password: "alice-pw".into(),
        },
    );
    let alice_key = ClientKeyPair::generate(KeyAlgorithm::P256).expect("alice key");
    let csr = alice_key.create_csr("alice", Some("OTAK")).expect("csr");
    let signed = client
        .sign_client_v2(csr.pem(), "ANDROID-ALICE", None, EnrollmentFormat::Json)
        .await
        .expect("enroll");

    let p12 = otak_pki::write_identity_pkcs12(
        "alice",
        alice_key.private_key_der(),
        signed.full_chain_der(),
        "p12-pass",
    )
    .expect("p12");
    let loaded = otak_pki::read_identity_pkcs12(&p12, "p12-pass").expect("read p12");
    assert_eq!(loaded.chain_der.len(), 2);
    assert_eq!(loaded.chain_der[1], ca.ca_cert_der());

    let router_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind router");
    let router_addr = router_listener.local_addr().expect("addr");
    let router = CotRouter::new(RouterConfig::default());
    let router_srv = tokio::spawn(async move {
        let _ = router
            .serve_insecure_tcp(router_listener, vec!["ops".into()])
            .await;
    });
    let cfg = ConnectionConfig {
        address: router_addr.to_string(),
        tls: None,
    };
    let mut c1 = connect(&cfg).await.expect("c1");
    let mut c2 = connect(&cfg).await.expect("c2");
    assert_eq!(
        c1.handshake(Duration::from_secs(2)).await.expect("hs1"),
        ProtocolVersion::V1
    );
    assert_eq!(
        c2.handshake(Duration::from_secs(2)).await.expect("hs2"),
        ProtocolVersion::V1
    );
    c1.send(&sample_sa_event("ALICE-SA-1")).await.expect("send");
    let got = timeout(Duration::from_secs(3), c2.next())
        .await
        .expect("timeout")
        .expect("next");
    assert_eq!(got.event().uid, "ALICE-SA-1");

    enroll_srv.abort();
    router_srv.abort();
}
