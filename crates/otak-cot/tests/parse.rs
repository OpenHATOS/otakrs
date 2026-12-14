// Synthetic fixtures follow the wiki CoT XML standard; see testdata/cot/README.md.
use otak_cot::{CotError, Event, MAX_EVENT_LEN, Point, UNKNOWN};

fn load(name: &str) -> Event {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    let xml = std::fs::read_to_string(format!("{path}{name}")).unwrap();
    Event::from_xml(&xml).unwrap()
}

#[test]
fn parses_atak_sa() {
    let e = load("atak_sa.xml");
    assert_eq!(e.uid, "ANDROID-35482910482910");
    assert_eq!(e.cot_type, "a-f-G-U-C");
    assert_eq!(e.point.lat, 32.840_695);
    assert_eq!(
        e.detail.contact().unwrap().callsign.as_deref(),
        Some("ALPHA-1")
    );
    assert_eq!(e.detail.group().unwrap().name.as_deref(), Some("Cyan"));
    assert_eq!(e.detail.status().unwrap().battery, Some(88));
}

#[test]
fn parses_sparse() {
    let e = load("sparse.xml");
    assert_eq!(
        (e.point.hae, e.point.ce, e.point.le),
        (UNKNOWN, UNKNOWN, UNKNOWN)
    );
    assert_eq!(e.detail.elements, Vec::new());
}

#[test]
fn keeps_unknown_detail_verbatim() {
    let e = load("plugin_detail.xml");
    let remarks = e.detail.get("remarks").unwrap();
    assert!(remarks.inner_xml.contains("<![CDATA["));
    assert!(remarks.inner_xml.contains("</event>"));
    let plugin = e.detail.get("__plugin").unwrap();
    assert_eq!(plugin.attrs, Vec::new());
    assert_eq!(plugin.inner_xml, "<outer mode=\"a&amp;b\"><inner/></outer>");
}

#[test]
fn unescapes_attrs() {
    let e = load("geochat.xml");
    assert_eq!(e.uid, "GeoChat.ANDROID-1.All.abc");
    assert_eq!(
        e.detail.get("__chat").unwrap().attrs[3],
        ("id".into(), "ANDROID-1.All".into())
    );
}

#[test]
fn rejects_missing_point() {
    let xml = r#"<event version="2.0" uid="u" type="a-f-G" time="2026-12-11T17:00:00Z" start="2026-12-11T17:00:00Z" stale="2026-12-11T17:05:00Z" how="m-g"><detail/></event>"#;
    assert!(matches!(
        Event::from_xml(xml),
        Err(CotError::MissingAttr("point"))
    ));
}

#[test]
fn rejects_oversize() {
    assert!(matches!(
        Event::from_xml(&"x".repeat(MAX_EVENT_LEN + 1)),
        Err(CotError::TooLarge)
    ));
}

#[test]
fn accepts_bom_and_declaration() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );
    let xml = format!(
        "\u{feff}<?xml version=\"1.0\"?>\n\n{}",
        std::fs::read_to_string(path).unwrap()
    );
    let e = Event::from_xml(&xml).unwrap();
    assert_eq!(e.uid, "ANDROID-35482910482910");
    assert_eq!(
        e.point,
        Point {
            lat: 32.840_695,
            lon: -83.632_402,
            hae: 105.4,
            ce: 9.8,
            le: 15.2,
        }
    );
}

#[test]
fn rejects_names_that_cannot_be_written_back() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    );
    let xml = std::fs::read_to_string(path)
        .unwrap()
        .replace("<contact ", "<contactpoint=\"*:-1:stcp\"/> <!--");
    assert!(matches!(Event::from_xml(&xml), Err(CotError::Xml(_))));
}

// Regression: fuzz/corpus/cot_xml/fuzz_regression_colon_prefix. Names were cut at the first
// colon, so `::x` became `:x` and `xml:lang` became `lang`.
#[test]
fn keeps_prefixed_and_colon_names_verbatim() {
    let xml = r#"<event version="2.0" uid="u" type="a-f-G" time="2026-12-11T17:00:00Z" start="2026-12-11T17:00:00Z" stale="2026-12-11T17:05:00Z" how="m-g"><point lat="0" lon="0" hae="0" ce="0" le="0"/><detail><x:tag xml:lang="en" ::k="v"/></detail></event>"#;
    let e = Event::from_xml(xml).unwrap();
    let el = e.detail.get("x:tag").unwrap();
    assert_eq!(
        el.attrs,
        vec![
            ("xml:lang".to_string(), "en".to_string()),
            ("::k".to_string(), "v".to_string())
        ]
    );
    assert_eq!(Event::from_xml(&e.to_xml()).unwrap(), e);
}
