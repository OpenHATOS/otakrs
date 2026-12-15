use otak_datapkg::DataPackage;
use otak_pki::{ClientKeyPair, KeyAlgorithm};
use otak_server_core::{OtakApiConfig, ServerCa, TokenClaims, otak_api_router, sign_jwt};
use serde_json::Value;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn make_jwt(sub: &str, secret: &[u8]) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    sign_jwt(
        &TokenClaims {
            sub: sub.into(),
            groups: vec!["ops".into()],
            iat: now,
            exp: now + 3600,
        },
        secret,
    )
}

async fn spawn_otak_api() -> (TempDir, SocketAddr, Vec<u8>, JoinHandle<()>) {
    let dir = TempDir::new().expect("tempdir");
    let ca = Arc::new(
        ServerCa::generate_and_save(
            "OTAK-API-CA",
            "OpenHATOS",
            &dir.path().join("ca.p12"),
            "ca-pass",
        )
        .expect("ca"),
    );
    let secret = b"otak-api-secret".to_vec();
    let app = otak_api_router(
        OtakApiConfig {
            hostname: "otak.example".into(),
            jwt_secret: secret.clone(),
            ..OtakApiConfig::default()
        },
        ca,
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    (dir, addr, secret, srv)
}

#[tokio::test]
async fn capabilities_session_logout_and_enrollment_tokens() {
    let (_dir, addr, secret, srv) = spawn_otak_api().await;
    let http = reqwest::Client::new();
    let base = format!("http://{addr}/otak/api/v1");
    let jwt = make_jwt("alice", &secret);

    let caps: Value = http
        .get(format!("{base}/capabilities"))
        .send()
        .await
        .expect("caps")
        .json()
        .await
        .expect("json");
    assert_eq!(caps["server"], "otak-server");
    assert_eq!(caps["ports"]["streamTls"], 8089);

    let sess: Value = http
        .get(format!("{base}/session"))
        .bearer_auth(&jwt)
        .send()
        .await
        .expect("sess")
        .json()
        .await
        .expect("json");
    assert_eq!(sess["username"], "alice");
    assert_eq!(sess["uid"], "WEB-alice");

    let tok_resp = http
        .post(format!("{base}/enrollment-tokens"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "ttlSeconds": 300, "label": "Pixel 8" }))
        .send()
        .await
        .expect("create tok");
    assert_eq!(tok_resp.status(), 201);
    let tok: Value = tok_resp.json().await.expect("tok json");
    let id = tok["id"].as_str().expect("id");
    assert!(
        tok["uri"]
            .as_str()
            .expect("uri")
            .starts_with("tak://com.atakmap.app/enroll?host=otak.example&username=alice&token=")
    );

    let qr = http
        .get(format!("{base}/enrollment-tokens/{id}/qr.svg"))
        .send()
        .await
        .expect("qr");
    assert_eq!(qr.status(), 200);
    assert!(qr.text().await.expect("svg").contains("<svg"));

    assert_eq!(
        http.delete(format!("{base}/enrollment-tokens/{id}"))
            .bearer_auth(&jwt)
            .send()
            .await
            .expect("revoke")
            .status(),
        204
    );
    assert_eq!(
        http.get(format!("{base}/enrollment-tokens/{id}/qr.svg"))
            .send()
            .await
            .expect("qr gone")
            .status(),
        410
    );

    assert_eq!(
        http.delete(format!("{base}/session"))
            .bearer_auth(&jwt)
            .send()
            .await
            .expect("del")
            .status(),
        204
    );
    assert_eq!(
        http.get(format!("{base}/session"))
            .bearer_auth(&jwt)
            .send()
            .await
            .expect("after")
            .status(),
        401
    );

    srv.abort();
}

#[tokio::test]
async fn connection_package_and_browser_csr_signing() {
    let (_dir, addr, secret, srv) = spawn_otak_api().await;
    let http = reqwest::Client::new();
    let base = format!("http://{addr}/otak/api/v1");
    let jwt = make_jwt("alice", &secret);

    let pkg_resp = http
        .get(format!(
            "{base}/connection-package?platform=atak&mode=enroll"
        ))
        .bearer_auth(&jwt)
        .send()
        .await
        .expect("pkg");
    assert_eq!(pkg_resp.status(), 200);
    let zip = pkg_resp.bytes().await.expect("zip");
    let pkg = DataPackage::read_zip(&zip).expect("read_zip");
    assert_eq!(pkg.manifest.uid, "otak-connect-atak");

    let forbidden = http
        .get(format!("{base}/connection-package?mode=certificate"))
        .bearer_auth(&jwt)
        .send()
        .await
        .expect("cert mode");
    assert_eq!(forbidden.status(), 403);

    let key = ClientKeyPair::generate(KeyAlgorithm::P256).expect("key");
    let csr = key.create_csr("alice", None).expect("csr");
    let cert_resp = http
        .post(format!("{base}/certs"))
        .bearer_auth(&jwt)
        .json(&serde_json::json!({ "csrPem": csr.pem(), "clientUid": "WEB-alice" }))
        .send()
        .await
        .expect("sign");
    assert_eq!(cert_resp.status(), 201);
    let cert_json: Value = cert_resp.json().await.expect("cert json");
    assert!(
        cert_json["certificatePem"]
            .as_str()
            .expect("pem")
            .contains("BEGIN CERTIFICATE")
    );

    srv.abort();
}
