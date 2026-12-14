// Characterization cases for otak-cot. Evidence types are defined in testdata/README.md.
use otak_cot::Event;

struct Case {
    id: &'static str,
    peer: &'static str,
    direction: &'static str,
    input: &'static str,
    evidence: &'static str,
    assertion: fn(&Event) -> Result<(), String>,
}

fn expect<T: PartialEq + std::fmt::Debug + ?Sized>(
    what: &str,
    got: &T,
    want: &T,
) -> Result<(), String> {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: expected {want:?}, got {got:?}"))
    }
}

const CASES: &[Case] = &[
    Case {
        id: "cot-001-atak-sa",
        peer: "ATAK-CIV (wiki Standard-CoT-XML example)",
        direction: "client to server",
        input: "atak_sa.xml",
        evidence: "synthetic",
        assertion: |e| {
            expect("type", e.cot_type.as_str(), "a-f-G-U-C")?;
            expect("uid", e.uid.as_str(), "ANDROID-35482910482910")
        },
    },
    Case {
        id: "cot-002-sparse-point",
        peer: "wiki Standard-CoT-XML",
        direction: "client to server",
        input: "sparse.xml",
        evidence: "synthetic",
        assertion: |e| expect("detail", &e.detail.elements.len(), &0),
    },
    Case {
        id: "cot-003-geochat",
        peer: "ATAK-CIV GeoChat shape",
        direction: "client to server",
        input: "geochat.xml",
        evidence: "synthetic",
        assertion: |e| expect("type", e.cot_type.as_str(), "b-t-f"),
    },
    Case {
        id: "cot-004-takp-greeting",
        peer: "TAK Server 5.9 greeting shape (wiki Standard-Stream-Negotiation)",
        direction: "server to client",
        input: "takp_v_takserver.xml",
        evidence: "synthetic",
        assertion: |e| expect("type", e.cot_type.as_str(), "t-x-takp-v"),
    },
];

#[test]
fn replay_cases_roundtrip() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    for case in CASES {
        let xml = std::fs::read_to_string(format!("{dir}{}", case.input)).unwrap();
        let ctx = |msg: String| {
            format!(
                "case {} ({} {}, {} evidence, input {}): {msg}",
                case.id, case.peer, case.direction, case.evidence, case.input
            )
        };
        let event = Event::from_xml(&xml).unwrap_or_else(|e| panic!("{}", ctx(e.to_string())));
        (case.assertion)(&event).unwrap_or_else(|m| panic!("{}", ctx(m)));
        let again =
            Event::from_xml(&event.to_xml()).unwrap_or_else(|e| panic!("{}", ctx(e.to_string())));
        assert_eq!(
            again,
            event,
            "{}",
            ctx("round trip changed the event".into())
        );
    }
}
