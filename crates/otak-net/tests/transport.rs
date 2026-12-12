// Ephemeral certificates generated per run with the system openssl; no keys are committed.
use otak_net::{ConnectionConfig, Identity, ServerTls, TlsConfig, accept, accept_plain, connect};
use otak_proto::{Payload, ProtocolVersion};
use std::path::PathBuf;
use tokio::net::TcpListener;

fn sa() -> otak_cot::Event {
    let xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    ))
    .unwrap();
    otak_cot::Event::from_xml(&xml).unwrap()
}

fn openssl(args: &[&str]) {
    let status = std::process::Command::new("openssl")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("openssl is required for the TLS test");
    assert!(status.success(), "openssl {args:?} failed");
}

/// One throwaway CA and one leaf per role.
fn certificates(dir: &std::path::Path) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    let ca_key = dir.join("ca.key");
    let ca_cert = dir.join("ca.pem");
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "1",
        "-subj",
        "/CN=OTAKRS-TEST-CA",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-keyout",
        ca_key.to_str().unwrap(),
        "-out",
        ca_cert.to_str().unwrap(),
    ]);
    let leaf = |name: &str, usage: &str, san: &str| {
        let key = dir.join(format!("{name}.key"));
        let csr = dir.join(format!("{name}.csr"));
        let cert = dir.join(format!("{name}.pem"));
        let ext = dir.join(format!("{name}.ext"));
        std::fs::write(
            &ext,
            format!("basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage={usage}\nsubjectAltName={san}\n"),
        )
        .unwrap();
        openssl(&[
            "req",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            &format!("/CN={name}"),
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            csr.to_str().unwrap(),
        ]);
        openssl(&[
            "x509",
            "-req",
            "-in",
            csr.to_str().unwrap(),
            "-CA",
            ca_cert.to_str().unwrap(),
            "-CAkey",
            ca_key.to_str().unwrap(),
            "-CAcreateserial",
            "-days",
            "1",
            "-extfile",
            ext.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
        ]);
        (cert, key)
    };
    let (server_cert, server_key) = leaf("server", "serverAuth", "IP:127.0.0.1");
    let (client_cert, client_key) = leaf("client", "clientAuth", "DNS:client");
    (ca_cert, server_cert, server_key, client_cert, client_key)
}

#[tokio::test]
async fn plain_tcp_negotiates_and_exchanges_events() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let mut connection = accept_plain(&listener).await.unwrap();
        let received = connection.next().await.unwrap();
        assert_eq!(received.event().uid, "ANDROID-35482910482910");
        connection.send(&sa()).await.unwrap();
    });
    let mut client = connect(&ConnectionConfig { address, tls: None })
        .await
        .unwrap();
    client.send(&sa()).await.unwrap();
    let echoed = client.next().await.unwrap();
    assert!(matches!(echoed, Payload::Xml(_)));
    assert_eq!(echoed.event().uid, "ANDROID-35482910482910");
    server.await.unwrap();
}

#[tokio::test]
async fn mutual_tls_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let (ca_cert_path, server_cert_path, server_key_path, client_cert_path, client_key_path) =
        certificates(dir.path());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let config = ServerTls {
        cert_chain: server_cert_path.clone(),
        key: server_key_path,
        client_ca: Some(ca_cert_path.clone()),
    };
    let server = tokio::spawn(async move {
        let mut connection = accept(&listener, &config).await.unwrap();
        let received = connection.next().await.unwrap();
        assert_eq!(received.event().uid, "ANDROID-35482910482910");
    });
    let mut client = connect(&ConnectionConfig {
        address,
        tls: Some(TlsConfig {
            server_name: None,
            ca: Some(ca_cert_path),
            identity: Some(Identity {
                cert_chain: client_cert_path,
                key: client_key_path,
            }),
        }),
    })
    .await
    .unwrap();
    client.send(&sa()).await.unwrap();
    assert_eq!(client.version(), ProtocolVersion::V0);
    server.await.unwrap();
}
