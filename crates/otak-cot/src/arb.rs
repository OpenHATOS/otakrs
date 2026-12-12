//! Strategies shared with the protobuf round-trip tests.

use crate::{CotTime, Detail, Element, Event, Point};
use proptest::prelude::*;

fn attr_value() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            Just('a'),
            Just('Z'),
            Just(' '),
            Just('&'),
            Just('<'),
            Just('>'),
            Just('"'),
            Just('\''),
            Just('é'),
            Just('Ω'),
        ],
        0..6,
    )
    .prop_map(String::from_iter)
}

fn time() -> impl Strategy<Value = CotTime> {
    (-62_167_219_200_000_i64..=253_402_300_799_999)
        .prop_map(|ms| CotTime::from_unix_ms(ms).expect("generated range is representable"))
}

/// Arbitrary representable event within the documented timestamp range.
pub fn arb_event() -> impl Strategy<Value = Event> {
    (
        "[A-Za-z0-9._-]{1,24}",
        "[abt]-[fhn][-GASUXF][A-Za-z0-9-]{0,8}",
        "[a-z-]{1,5}",
        (time(), time(), time()),
        (
            -90.0_f64..=90.0,
            -180.0_f64..=180.0,
            -1.0e7_f64..=1.0e7,
            -1.0e7_f64..=1.0e7,
            -1.0e7_f64..=1.0e7,
        ),
        proptest::collection::vec(
            (
                "[a-z_]{1,10}",
                proptest::collection::vec(attr_value(), 0..3),
                prop_oneof![
                    Just(String::new()),
                    Just("<x a=\"1\"/>".to_owned()),
                    Just("<y><![CDATA[</event>]]></y>".to_owned()),
                ],
            ),
            0..4,
        ),
    )
        .prop_map(
            |(uid, cot_type, how, (time, start, stale), (lat, lon, hae, ce, le), elements)| Event {
                version: "2.0".into(),
                uid,
                cot_type,
                how,
                time,
                start,
                stale,
                access: Some("Undefined".into()),
                qos: None,
                opex: None,
                caveat: None,
                releaseable_to: None,
                point: Point {
                    lat,
                    lon,
                    hae,
                    ce,
                    le,
                },
                detail: Detail {
                    elements: elements
                        .into_iter()
                        .map(|(name, attrs, inner_xml)| Element {
                            name,
                            attrs: attrs
                                .into_iter()
                                .enumerate()
                                .map(|(index, value)| (format!("n{index}"), value))
                                .collect(),
                            inner_xml,
                        })
                        .collect(),
                },
            },
        )
}
