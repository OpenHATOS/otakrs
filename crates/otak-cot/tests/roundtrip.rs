// Synthetic fixtures; see testdata/cot/README.md.
use otak_cot::{Event, Point, UNKNOWN, arb::arb_event};
use proptest::prelude::*;
use std::fs;

const FIXTURES: [&str; 4] = [
    "atak_sa.xml",
    "sparse.xml",
    "plugin_detail.xml",
    "geochat.xml",
];

fn load(name: &str) -> Event {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    Event::from_xml(&fs::read_to_string(format!("{path}{name}")).unwrap()).unwrap()
}

#[test]
fn roundtrip_fixtures() {
    for name in FIXTURES {
        let event = load(name);
        assert_eq!(Event::from_xml(&event.to_xml()).unwrap(), event, "{name}");
    }
}

#[test]
fn sentinel_format() {
    let event = Event::builder("u", "a-f-G").build().unwrap();
    let xml = event.to_xml();
    assert!(xml.contains(r#"hae="9999999""#), "{xml}");
    assert_eq!(
        event.point,
        Point {
            lat: 0.0,
            lon: 0.0,
            hae: UNKNOWN,
            ce: UNKNOWN,
            le: UNKNOWN
        }
    );
}

#[test]
fn empty_element_is_self_closing() {
    let event = load("plugin_detail.xml").to_xml();
    assert!(event.contains("<remarks source=\"x\">"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn roundtrip_arbitrary(event in arb_event()) {
        let xml = event.to_xml();
        prop_assert_eq!(Event::from_xml(&xml).unwrap(), event, "xml = {}", xml);
    }
}
