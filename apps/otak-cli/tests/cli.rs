use std::process::Command;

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
