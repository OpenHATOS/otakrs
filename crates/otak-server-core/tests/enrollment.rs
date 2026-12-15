use otak_datapkg::DataPackage;
use otak_marti::{Auth, EnrollmentFormat, MartiClient, MartiError};
use otak_pki::{ClientKeyPair, KeyAlgorithm};
use otak_server_core::{EnrollmentServiceConfig, ServerCa, ServerStore, User, enrollment_router};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use x509_parser::prelude::{FromDer, X509Certificate};

async fn spawn_enrollment_server() -> (TempDir, Arc<ServerCa>, SocketAddr, JoinHandle<()>) {
    let dir = TempDir::new().expect("tempdir");
    let ca = Arc::new(
        ServerCa::generate_and_save(
            "OTAK-Enroll-CA",
            "OpenHATOS",
            &dir.path().join("ca.p12"),
            "ca-pass",
        )
        .expect("ca"),
    );
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    store
        .upsert_user(&User {
            username: "alice".into(),
            secret: "s3cr3t".into(),
            groups: vec!["__ANON__".into()],
            active: true,
        })
        .expect("user");

    let app = enrollment_router(
        Arc::clone(&ca),
        store,
        EnrollmentServiceConfig {
            organization: "OpenHATOS".into(),
            org_unit: "OPS".into(),
            validity_days: 90,
            stream_connect_string: "tak.example:8089:ssl".into(),
            truststore_password: "trust-pass".into(),
        },
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });
    (dir, ca, addr, server)
}

#[test]
fn server_ca_persists_encrypted_and_rejects_wrong_passphrase() {
    let dir = TempDir::new().expect("tempdir");
    let ca_path = dir.path().join("ca.p12");

    let ca = ServerCa::generate_and_save("OTAK-Root-CA", "OpenHATOS", &ca_path, "ca-secret")
        .expect("generate ca");
    let orig_der = ca.ca_cert_der().to_vec();

    let wrong = ServerCa::load_encrypted(&ca_path, "wrong-secret");
    assert!(wrong.is_err(), "wrong passphrase must fail");

    let reloaded = ServerCa::load_encrypted(&ca_path, "ca-secret").expect("reload ca");
    assert_eq!(reloaded.ca_cert_der(), orig_der.as_slice());

    let key = ClientKeyPair::generate(KeyAlgorithm::P256).expect("key");
    let csr = key.create_csr("alice", Some("OpenHATOS")).expect("csr");
    let signed = reloaded
        .sign_client_csr(csr.pem(), "alice")
        .expect("sign after reload");
    let (_, cert) = X509Certificate::from_der(&signed).expect("parse signed cert");
    let cn = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|attr| attr.as_str().ok());
    assert_eq!(cn, Some("alice"));
}

#[tokio::test]
async fn enrollment_router_config_signing_and_cn_enforcement() {
    let (_dir, ca, addr, server) = spawn_enrollment_server().await;
    let base_url = format!("http://{addr}/Marti");
    let client = MartiClient::new(
        base_url.clone(),
        Auth::Basic {
            username: "alice".into(),
            password: "s3cr3t".into(),
        },
    );

    let cfg = client.tls_config().await.expect("tls_config");
    assert_eq!(cfg.validity_days, Some(90));
    assert!(
        cfg.name_entries
            .iter()
            .any(|e| e.name == "O" && e.value == "OpenHATOS")
    );
    assert!(
        cfg.name_entries
            .iter()
            .any(|e| e.name == "OU" && e.value == "OPS")
    );

    let bad_client = MartiClient::new(
        base_url,
        Auth::Basic {
            username: "alice".into(),
            password: "wrong".into(),
        },
    );
    let err = bad_client.tls_config().await.expect_err("must reject 401");
    assert!(matches!(err, MartiError::Status { status: 401, .. }));

    let key = ClientKeyPair::generate(KeyAlgorithm::P256).expect("key");
    let good_csr = key.create_csr("alice", Some("OpenHATOS")).expect("csr");

    for fmt in [EnrollmentFormat::Json, EnrollmentFormat::Xml] {
        let signed = client
            .sign_client_v2(good_csr.pem(), "ANDROID-ALICE", Some("5.1"), fmt)
            .await
            .expect("sign_client_v2");
        assert_eq!(signed.ca_chain_der, vec![ca.ca_cert_der().to_vec()]);
        let (_, leaf) = X509Certificate::from_der(&signed.signed_cert_der).expect("leaf x509");
        let cn = leaf
            .subject()
            .iter_common_name()
            .next()
            .and_then(|a| a.as_str().ok());
        assert_eq!(cn, Some("alice"));
    }

    let spoofed_csr = key.create_csr("admin", None).expect("spoofed csr");
    let err = client
        .sign_client_v2(
            spoofed_csr.pem(),
            "ANDROID-ALICE",
            None,
            EnrollmentFormat::Json,
        )
        .await
        .expect_err("spoofed CN must be rejected");
    assert!(matches!(err, MartiError::Status { status: 400, .. }));

    server.abort();
}

#[tokio::test]
async fn enrollment_router_serves_profile_data_package() {
    let (_dir, ca, addr, server) = spawn_enrollment_server().await;
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}/Marti/api/tls/profile/enrollment"))
        .basic_auth("alice", Some("s3cr3t"))
        .send()
        .await
        .expect("profile req");
    assert_eq!(resp.status(), 200);
    let zip_bytes = resp.bytes().await.expect("profile bytes");
    let pkg = DataPackage::read_zip(&zip_bytes).expect("parse profile zip");
    assert_eq!(pkg.manifest.uid, "otak-enrollment-profile");

    let pref_bytes = pkg
        .files
        .iter()
        .find(|(name, _)| name == "certs/server.pref")
        .map(|(_, data)| data.as_slice())
        .expect("server.pref");
    let pref_xml = std::str::from_utf8(pref_bytes).expect("utf8 pref");
    assert!(pref_xml.contains("tak.example:8089:ssl"));
    assert!(pref_xml.contains("enrollForCertificateWithTrust"));

    let trust_bytes = pkg
        .files
        .iter()
        .find(|(name, _)| name == "certs/truststore.p12")
        .map(|(_, data)| data.as_slice())
        .expect("truststore.p12");
    let trusted = otak_pki::read_truststore_pkcs12(trust_bytes, "trust-pass").expect("truststore");
    assert_eq!(trusted, vec![ca.ca_cert_der().to_vec()]);

    server.abort();
}
