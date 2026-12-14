use std::io::{BufRead, BufReader, Write};
use std::net::Ipv4Addr;
use std::process::{Command, Stdio};
use std::time::Duration;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_otak")
}

#[test]
fn prints_version() {
    let output = Command::new(binary()).arg("version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("otak "), "{stdout}");
}

#[test]
fn missing_arguments_exit_with_usage_code() {
    let output = Command::new(binary()).arg("send").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn p12_flags_are_documented_and_conflict_with_pem() {
    let help = Command::new(binary())
        .args(["send", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let stdout = String::from_utf8(help.stdout).unwrap();
    assert!(stdout.contains("--p12"), "{stdout}");
    assert!(stdout.contains("--p12-pass"), "{stdout}");

    let conflict = Command::new(binary())
        .args([
            "send",
            "--to",
            "127.0.0.1:8089",
            "--uid",
            "u1",
            "--type",
            "a-f-G",
            "--lat",
            "0",
            "--lon",
            "0",
            "--p12",
            "client.p12",
            "--cert",
            "client.pem",
            "--key",
            "client.key",
        ])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn help_documents_subcommands_and_global_options() {
    let output = Command::new(binary()).arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "version",
        "send",
        "chat",
        "listen",
        "mesh",
        "probe",
        "--config",
        "--format",
        "--verbose",
        "--to",
    ] {
        assert!(
            stdout.contains(expected),
            "missing `{expected}` in:\n{stdout}"
        );
    }
}

#[tokio::test]
async fn sends_fixture_using_config_file_and_json_output() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let mut connection = otak_net::accept_plain(&listener).await.unwrap();
        let payload = connection.next().await.unwrap();
        assert_eq!(payload.event().uid, "ANDROID-35482910482910");
        connection.send(payload.event()).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("otak.toml");
    std::fs::write(
        &config_path,
        format!("to = \"{address}\"\nformat = \"json\"\n"),
    )
    .unwrap();

    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );
    let config_arg = config_path.to_str().unwrap().to_owned();
    let output = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "send",
                "--config",
                &config_arg,
                "--xml",
                fixture,
                "--wait",
                "1",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(parsed["uid"], "ANDROID-35482910482910");
    assert_eq!(parsed["type"], "a-f-G-U-C");
    server.await.unwrap();
}

#[tokio::test]
async fn sends_fixture_to_a_plain_listener() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let mut connection = otak_net::accept_plain(&listener).await.unwrap();
        let payload = connection.next().await.unwrap();
        assert_eq!(payload.event().uid, "ANDROID-35482910482910");
    });
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );
    let output = Command::new(binary())
        .args(["send", "--to", &address, "--xml", fixture])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    server.await.unwrap();
}

#[tokio::test]
async fn sends_from_stdin_and_snapshots_line_output() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let mut connection = otak_net::accept_plain(&listener).await.unwrap();
        let payload = connection.next().await.unwrap();
        connection.send(payload.event()).await.unwrap();
    });

    let xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    ))
    .unwrap();
    let output = tokio::task::spawn_blocking(move || {
        let mut child = Command::new(binary())
            .args([
                "send", "--to", &address, "--stdin", "--format", "line", "--wait", "1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(xml.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();

    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.trim(),
        "2026-12-11T17:00:00.000Z a-f-G-U-C ANDROID-35482910482910 (32.84069, -83.63240) [ALPHA-1]"
    );
    server.await.unwrap();
}

#[tokio::test]
async fn sends_over_udp_multicast_mesh() {
    let receiver = otak_net::MeshSocket::bind(&otak_net::MeshConfig {
        group: otak_net::DEFAULT_MESH_GROUP,
        port: 0,
        interface: Ipv4Addr::LOCALHOST,
        ..otak_net::MeshConfig::default()
    })
    .unwrap();
    let target = receiver.target().to_string();
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );

    let output = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "send",
                "--mesh",
                &target,
                "--interface",
                "127.0.0.1",
                "--xml",
                fixture,
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(output.status.success(), "{output:?}");

    let (payload, _) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("timed out waiting for CLI mesh datagram")
        .unwrap();
    assert_eq!(payload.event().uid, "ANDROID-35482910482910");
}

#[tokio::test]
async fn listen_filters_by_type_and_uid_with_snapshot_output() {
    let sa_xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    ))
    .unwrap();
    let sa_event = otak_cot::Event::from_xml(&sa_xml).unwrap();
    let chat_event = otak_cot::geochat::message("All", "BRAVO", "BRAVO-1", "hello", sa_event.time);

    // 1. Filter by --type a-f with --format line
    let listener1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr1 = listener1.local_addr().unwrap().to_string();
    let sa_clone = sa_event.clone();
    let chat_clone = chat_event.clone();
    let server1 = tokio::spawn(async move {
        let mut conn = otak_net::accept_plain(&listener1).await.unwrap();
        conn.send(&chat_clone).await.unwrap();
        conn.send(&sa_clone).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(200), conn.next()).await;
    });

    let out1 = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "listen", "--to", &addr1, "--type", "a-f", "--count", "1", "--format", "line",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out1.status.success(), "{out1:?}");
    assert_eq!(
        String::from_utf8(out1.stdout).unwrap().trim(),
        "2026-12-11T17:00:00.000Z a-f-G-U-C ANDROID-35482910482910 (32.84069, -83.63240) [ALPHA-1]"
    );
    server1.await.unwrap();

    // 2. Filter by --uid with --format json
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap().to_string();
    let server2 = tokio::spawn(async move {
        let mut conn = otak_net::accept_plain(&listener2).await.unwrap();
        conn.send(&chat_event).await.unwrap();
        conn.send(&sa_event).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(200), conn.next()).await;
    });

    let out2 = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "listen",
                "--to",
                &addr2,
                "--uid",
                "ANDROID-35482910482910",
                "--count",
                "1",
                "--format",
                "json",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(out2.status.success(), "{out2:?}");
    let parsed: serde_json::Value =
        serde_json::from_str(String::from_utf8(out2.stdout).unwrap().trim()).unwrap();
    assert_eq!(parsed["uid"], "ANDROID-35482910482910");
    assert_eq!(parsed["type"], "a-f-G-U-C");
    assert_eq!(parsed["callsign"], "ALPHA-1");
    server2.await.unwrap();
}

#[tokio::test]
async fn two_mesh_cli_instances_see_each_other_on_loopback() {
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let group = format!("{}:{port}", otak_net::DEFAULT_MESH_GROUP);

    let mut child_a = Command::new(binary())
        .args([
            "mesh",
            "--join",
            &group,
            "--interface",
            "127.0.0.1",
            "--uid",
            "PEER-A",
            "--callsign",
            "ALPHA",
            "--interval-ms",
            "40",
            "--format",
            "line",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut child_b = Command::new(binary())
        .args([
            "mesh",
            "--join",
            &group,
            "--interface",
            "127.0.0.1",
            "--uid",
            "PEER-B",
            "--callsign",
            "BRAVO",
            "--interval-ms",
            "40",
            "--format",
            "line",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let stdout_a = child_a.stdout.take().unwrap();
    let stdout_b = child_b.stdout.take().unwrap();

    let read_a = tokio::task::spawn_blocking(move || {
        let mut line = String::new();
        BufReader::new(stdout_a).read_line(&mut line).unwrap();
        line
    });
    let read_b = tokio::task::spawn_blocking(move || {
        let mut line = String::new();
        BufReader::new(stdout_b).read_line(&mut line).unwrap();
        line
    });

    let result = tokio::time::timeout(Duration::from_secs(5), async {
        (read_a.await.unwrap(), read_b.await.unwrap())
    })
    .await;

    let _ = child_a.kill();
    let _ = child_b.kill();
    let _ = child_a.wait();
    let _ = child_b.wait();

    let (line_a, line_b) =
        result.expect("timed out waiting for mesh CLI peers to discover each other");
    assert!(
        line_a.contains("PEER-B") && line_a.contains("[BRAVO]"),
        "{line_a}"
    );
    assert!(!line_a.contains("PEER-A"), "{line_a}");
    assert!(
        line_b.contains("PEER-A") && line_b.contains("[ALPHA]"),
        "{line_b}"
    );
    assert!(!line_b.contains("PEER-B"), "{line_b}");
}

#[tokio::test]
async fn probe_reports_open_port_negotiated_version_and_closed_port() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let open_port = listener.local_addr().unwrap().port();

    let unused = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = unused.local_addr().unwrap().port();
    drop(unused);

    let server = tokio::spawn(async move {
        // First accept is the TCP reachability check; second accept is the TAK stream probe.
        let _ = listener.accept().await.unwrap();
        let mut conn = otak_net::accept_plain(&listener).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(2), conn.next()).await;
    });

    let ports_arg = format!("{open_port},{closed_port}");
    let output = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "probe",
                "--host",
                "127.0.0.1",
                "--ports",
                &ports_arg,
                "--timeout-ms",
                "800",
                "--format",
                "json",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();

    assert!(output.status.success(), "{output:?}");
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8(output.stdout).unwrap()).unwrap();
    assert_eq!(parsed["host"], "127.0.0.1");
    let ports = parsed["ports"].as_array().unwrap();
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0]["port"], open_port);
    assert_eq!(ports[0]["open"], true);
    assert_eq!(ports[0]["protocol"], "v1");
    assert_eq!(ports[0]["server_uid"], "otak-server");
    assert_eq!(ports[1]["port"], closed_port);
    assert_eq!(ports[1]["open"], false);
    server.await.unwrap();
}

#[test]
fn datapkg_build_and_inspect_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("sample.txt");
    let zip_path = dir.path().join("bundle.zip");
    std::fs::write(&sample, b"hello-tak").unwrap();

    let build = Command::new(binary())
        .args([
            "datapkg",
            "build",
            "--uid",
            "dp-1",
            "--name",
            "Test Bundle",
            "--output",
            zip_path.to_str().unwrap(),
            "--file",
            sample.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let inspect = Command::new(binary())
        .args([
            "datapkg",
            "inspect",
            zip_path.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(inspect.status.success(), "{inspect:?}");
    let parsed: serde_json::Value =
        serde_json::from_str(&String::from_utf8(inspect.stdout).unwrap()).unwrap();
    assert_eq!(parsed["uid"], "dp-1");
    assert_eq!(parsed["name"], "Test Bundle");
    assert_eq!(parsed["files"][0]["path"], "sample.txt");
    assert_eq!(parsed["files"][0]["bytes"], 9);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end enroll and mTLS stream test"
)]
async fn enroll_stores_p12_and_connects_over_mtls_stream() {
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::{get, post};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use rcgen::{
        BasicConstraints, CertificateParams, CertificateSigningRequestParams, DistinguishedName,
        DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, SanType,
    };
    use std::sync::Arc;

    // 1. Ephemeral CA + server certificate for the mTLS stream.
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let mut ca_dn = DistinguishedName::new();
    ca_dn.push(DnType::CommonName, "OTAK-ENROLL-CA");
    ca_params.distinguished_name = ca_dn;
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let ca_der = ca_cert.der().to_vec();
    let issuer = Arc::new(Issuer::new(ca_params, ca_key));

    let server_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let mut server_params = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    server_params
        .subject_alt_names
        .push(SanType::IpAddress(std::net::IpAddr::V4(
            Ipv4Addr::LOCALHOST,
        )));
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server_params.signed_by(&server_key, &issuer).unwrap();

    // 2. Mock Marti enrollment server signing incoming CSRs with the ephemeral CA.
    let ca_b64 = STANDARD.encode(&ca_der);
    let issuer_for_sign = Arc::clone(&issuer);
    let app = Router::new()
        .route(
            "/Marti/api/tls/config",
            get(|| async {
                (
                    StatusCode::OK,
                    r#"<certificateConfig validityDays="30"><nameEntries><nameEntry name="O" value="OTAK"/></nameEntries></certificateConfig>"#,
                )
            }),
        )
        .route(
            "/Marti/api/tls/signClient/v2",
            post(move |body: String| {
                let issuer = Arc::clone(&issuer_for_sign);
                let ca_b64 = ca_b64.clone();
                async move {
                    let mut csr = CertificateSigningRequestParams::from_pem(&body).unwrap();
                    csr.params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
                    let signed = csr.signed_by(&issuer).unwrap();
                    let leaf_b64 = STANDARD.encode(signed.der().as_ref());
                    (
                        StatusCode::OK,
                        format!(r#"{{"signedCert":"{leaf_b64}","ca0":"{ca_b64}"}}"#),
                    )
                }
            }),
        );

    let marti_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let marti_addr = marti_listener.local_addr().unwrap();
    let marti_server = tokio::spawn(async move {
        axum::serve(marti_listener, app).await.unwrap();
    });

    // 3. Run `otak enroll` CLI.
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("creds");
    let out_dir_arg = out_dir.to_str().unwrap().to_owned();
    let marti_url = format!("http://{marti_addr}/Marti");
    let enroll_out = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "enroll",
                "--url",
                &marti_url,
                "--username",
                "alice",
                "--password",
                "secret",
                "--out-dir",
                &out_dir_arg,
                "--bundle-pass",
                "testpass",
                "--format",
                "json",
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(enroll_out.status.success(), "{enroll_out:?}");

    let p12_path = out_dir.join("client.p12");
    let ca_pem_path = out_dir.join("ca.pem");
    assert!(p12_path.is_file());
    assert!(out_dir.join("truststore.p12").is_file());
    assert!(ca_pem_path.is_file());

    // 4. Use the enrolled PKCS#12 identity + CA PEM to send CoT over an mTLS stream.
    let server_cert_path = dir.path().join("server.pem");
    let server_key_path = dir.path().join("server.key");
    std::fs::write(&server_cert_path, server_cert.pem()).unwrap();
    std::fs::write(&server_key_path, server_key.serialize_pem()).unwrap();

    let stream_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stream_addr = stream_listener.local_addr().unwrap().to_string();
    let server_tls = otak_net::ServerTls {
        cert_chain: server_cert_path,
        key: server_key_path,
        client_ca: Some(ca_pem_path.clone()),
    };
    let stream_server = tokio::spawn(async move {
        let mut conn = otak_net::accept(&stream_listener, &server_tls)
            .await
            .unwrap();
        let payload = conn.next().await.unwrap();
        assert_eq!(payload.event().uid, "ANDROID-35482910482910");
    });

    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );
    let send_out = tokio::task::spawn_blocking(move || {
        Command::new(binary())
            .args([
                "send",
                "--to",
                &stream_addr,
                "--ca",
                ca_pem_path.to_str().unwrap(),
                "--p12",
                p12_path.to_str().unwrap(),
                "--p12-pass",
                "testpass",
                "--xml",
                fixture,
            ])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(send_out.status.success(), "{send_out:?}");

    stream_server.await.unwrap();
    marti_server.abort();
}
