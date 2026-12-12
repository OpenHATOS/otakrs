// Synthetic fixtures from testdata/cot; see its README for provenance.
use otak_cot::{CotTime, Detail, Element, Event};
use otak_proto::{ConvertError, from_tak_message, to_tak_message};
use prost::Message;

const FIXTURES: [&str; 4] = [
    "atak_sa.xml",
    "sparse.xml",
    "plugin_detail.xml",
    "geochat.xml",
];

fn load(name: &str) -> Event {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    Event::from_xml(&std::fs::read_to_string(format!("{path}{name}")).unwrap()).unwrap()
}

fn element(name: &str, attrs: &[(&str, &str)], inner: &str) -> Element {
    Element {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        inner_xml: inner.into(),
    }
}

fn with_detail(elements: Vec<Element>) -> Event {
    let mut event = Event::builder("u-1", "a-f-G-U-C")
        .time("2026-12-11T17:00:00.000Z".parse::<CotTime>().unwrap())
        .build()
        .unwrap();
    event.detail = Detail { elements };
    event
}

/// Protobuf reorders typed attributes and elements; compare canonical form.
fn canonical(mut event: Event) -> Event {
    for element in &mut event.detail.elements {
        element.attrs.sort_by(|left, right| left.0.cmp(&right.0));
    }
    event.semantic()
}

#[test]
fn sa_promotes_typed() {
    let message = to_tak_message(&load("atak_sa.xml")).unwrap();
    let detail = message.cot_event.unwrap().detail.unwrap();
    assert_eq!(detail.contact.unwrap().callsign, "ALPHA-1");
    assert_eq!(detail.group.unwrap().name, "Cyan");
    assert_eq!(detail.status.unwrap().battery, 88);
    assert_eq!(detail.takv.unwrap().platform, "ATAK-CIV");
    assert_eq!(detail.xml_detail, "");
}

#[test]
fn extra_attr_stays_xml() {
    let message = to_tak_message(&with_detail(vec![element(
        "contact",
        &[("callsign", "A"), ("phone", "555")],
        "",
    )]))
    .unwrap();
    let detail = message.cot_event.unwrap().detail.unwrap();
    assert!(detail.contact.is_none());
    assert!(detail.xml_detail.contains("phone=\"555\""));
}

#[test]
fn repeated_name_stays_xml() {
    let event = with_detail(vec![
        element("contact", &[("callsign", "A")], ""),
        element("note", &[], ""),
        element("contact", &[("callsign", "B")], ""),
    ]);
    let message = to_tak_message(&event).unwrap();
    let detail = message.cot_event.clone().unwrap().detail.unwrap();
    assert!(detail.contact.is_none());
    assert_eq!(detail.xml_detail.matches("<contact").count(), 2);
    assert_eq!(
        from_tak_message(&message).unwrap().detail,
        event.detail,
        "xmlDetail order is preserved"
    );
}

#[test]
fn empty_value_and_missing_battery_stay_xml() {
    for (name, attrs) in [
        ("contact", &[("callsign", "")][..]),
        ("status", &[][..]),
        ("track", &[("speed", "1.5")][..]),
        ("status", &[("battery", "abc")][..]),
    ] {
        let event = with_detail(vec![element(name, attrs, "")]);
        let detail = to_tak_message(&event)
            .unwrap()
            .cot_event
            .unwrap()
            .detail
            .unwrap();
        assert!(detail.xml_detail.starts_with('<'), "{name} {attrs:?}");
    }
}

#[test]
fn receiver_prefers_xml_detail() {
    let mut message = to_tak_message(&load("atak_sa.xml")).unwrap();
    let detail = message.cot_event.as_mut().unwrap().detail.as_mut().unwrap();
    detail.xml_detail = r#"<contact callsign="B"/>"#.into();
    let event = from_tak_message(&message).unwrap();
    let contacts: Vec<_> = event
        .detail
        .elements
        .iter()
        .filter(|element| element.name == "contact")
        .collect();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].attrs, vec![("callsign".into(), "B".into())]);
}

#[test]
fn fixtures_roundtrip_through_protobuf() {
    for name in FIXTURES {
        let event = load(name);
        let bytes = to_tak_message(&event).unwrap().encode_to_vec();
        let decoded = otak_proto::TakMessage::decode(bytes.as_slice()).unwrap();
        assert_eq!(
            canonical(from_tak_message(&decoded).unwrap()),
            canonical(event),
            "{name}"
        );
    }
}

#[test]
fn rejects_unrepresentable_times() {
    let mut event = load("sparse.xml");
    event.time = CotTime::from_unix_ms(-1).unwrap();
    assert!(matches!(
        to_tak_message(&event),
        Err(ConvertError::Time("time"))
    ));

    let mut message = to_tak_message(&load("sparse.xml")).unwrap();
    message.cot_event.as_mut().unwrap().send_time = 253_402_300_800_000;
    assert!(matches!(
        from_tak_message(&message),
        Err(ConvertError::Time("sendTime"))
    ));
}

#[cfg(feature = "proptest")]
mod properties {
    use super::*;
    use otak_cot::arb::arb_event;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn arbitrary_events_roundtrip(mut event in arb_event()) {
            event.access = None;
            // Arbitrary names may collide with typed fields; RFC-0002 covers those separately.
            prop_assume!(!event.detail.elements.iter().any(|element| {
                otak_cot::TYPED_ELEMENTS.contains(&element.name.as_str())
            }));
            // v1 has no pre-epoch representation.
            prop_assume!([event.time, event.start, event.stale]
                .iter()
                .all(|time| time.unix_ms() >= 0));
            let message = to_tak_message(&event).unwrap();
            prop_assert_eq!(
                canonical(from_tak_message(&message).unwrap()),
                canonical(event)
            );
        }
    }
}
