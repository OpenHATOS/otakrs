use otak_wasm::{OtakWasmClient, WasmEventJson};

#[test]
fn wasm_client_login_connect_and_v1_round_trip() {
    assert_eq!(
        OtakWasmClient::login_form_body("alice", "p@ss word"),
        "grant_type=password&username=alice&password=p%40ss%20word"
    );
    assert_eq!(
        OtakWasmClient::connect_url("https://otak.example:8443/"),
        "wss://otak.example:8443/takproto/1"
    );

    let mut client = OtakWasmClient::new("WEB-1", "WEB-ALPHA");
    let xml = r#"<event version="2.0" uid="UNIT-7" type="a-f-G-U-C" how="m-g" time="2023-11-14T22:13:20Z" start="2023-11-14T22:13:20Z" stale="2023-11-14T22:14:20Z"><point lat="38.8977" lon="-77.0365" hae="10.0" ce="5.0" le="5.0"/><detail><contact callsign="DELTA-7"/></detail></event>"#;
    let frame = client.encode_xml_to_v1(xml).expect("encode v1");
    assert_eq!(frame[0], 0xBF);

    let decoded_json = client
        .on_frame(&frame, 1_700_000_000_000.0)
        .expect("on_frame");
    let events: Vec<WasmEventJson> = serde_json::from_str(&decoded_json).expect("json");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].uid, "UNIT-7");

    assert!(client.units_json().contains("DELTA-7"));
    assert_eq!(client.prune_stale(1_700_000_100_000.0), 1);
    assert_eq!(client.units_json(), "{}");
}

#[test]
fn encodes_pin_and_geochat_frames_and_ships_webtak_frontend_assets() {
    let mut client = OtakWasmClient::new("WEB-2", "WEB-BRAVO");

    let pin_frame = client
        .encode_pin_to_v1("PIN-1", "CP-1", "a-u-G", 38.89, -77.03, 1_700_000_000_000.0)
        .expect("encode pin");
    assert_eq!(pin_frame[0], 0xBF);
    let pin_decoded = client
        .on_frame(&pin_frame, 1_700_000_000_000.0)
        .expect("decode pin");
    assert!(pin_decoded.contains("PIN-1"));

    let chat_frame = client
        .encode_geochat_to_v1(
            "All",
            "WEB-BRAVO",
            "WEB-2",
            "webtak check",
            1_700_000_000_000.0,
        )
        .expect("encode geochat");
    assert_eq!(chat_frame[0], 0xBF);
    let chat_decoded = client
        .on_frame(&chat_frame, 1_700_000_000_000.0)
        .expect("decode geochat");
    assert!(chat_decoded.contains("b-t-f"));

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    let html = std::fs::read_to_string(root.join("index.html")).expect("index.html");
    let css = std::fs::read_to_string(root.join("styles.css")).expect("styles.css");
    let js = std::fs::read_to_string(root.join("app.js")).expect("app.js");

    assert!(html.contains("mapCanvas"));
    assert!(css.contains("#mapCanvas"));
    assert!(js.contains("OtakWasmClient"));
    assert!(js.contains("/oauth/token"));
    assert!(js.contains("/takproto/1"));
    assert!(js.contains("/otak/api/v1/capabilities"));
    assert!(js.contains("/otak/api/v1/session"));
}
