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
