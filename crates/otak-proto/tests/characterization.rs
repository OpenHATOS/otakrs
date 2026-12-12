// Sanitized TAK Server 5.9 RELEASE-24 captures; see testdata/proto/README.md.
use otak_cot::{CotTime, Event};
use otak_proto::{
    ClientNegotiator, Control, NegotiationStep, ProtocolVersion, StreamDecoder, classify,
};

fn capture(name: &str) -> Vec<u8> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/proto/");
    std::fs::read(format!("{path}{name}")).unwrap()
}

fn event(name: &str) -> Event {
    let xml = String::from_utf8(capture(name)).unwrap();
    Event::from_xml(&xml).unwrap()
}

fn now() -> CotTime {
    CotTime::from_unix_ms(1_797_008_400_000).unwrap()
}

#[test]
fn server_greeting_offers_v1() {
    assert_eq!(
        classify(&event("takserver_59_greeting.xml")),
        Some(Control::VersionOffer(vec![1]))
    );
}

#[test]
fn client_negotiates_v1_against_captured_messages() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    let NegotiationStep::Send(request) =
        client.on_event(&event("takserver_59_greeting.xml"), now())
    else {
        panic!("captured greeting must produce a version request");
    };
    assert_eq!(classify(&request), Some(Control::Request(1)));
    assert_eq!(
        client.on_event(&event("takserver_59_response.xml"), now()),
        NegotiationStep::Switch(ProtocolVersion::V1)
    );
    assert_eq!(client.version(), ProtocolVersion::V1);
}

#[test]
fn captured_rejection_keeps_v0() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    assert_eq!(
        classify(&event("takserver_59_reject.xml")),
        Some(Control::Response(false))
    );
    assert_eq!(
        client.on_event(&event("takserver_59_reject.xml"), now()),
        NegotiationStep::Consumed
    );
    assert_eq!(client.version(), ProtocolVersion::V0);
}

#[test]
fn decodes_relayed_v1_position_from_server() {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V1);
    decoder.push(&capture("takserver_59_relay.bin"));
    let payload = decoder.next().expect("one frame").expect("valid frame");
    assert!(matches!(payload, otak_proto::Payload::Proto(_)));
    let relayed = payload.event();
    assert_eq!(relayed.uid, "otakrs-lab-1");
    assert_eq!(relayed.cot_type, "a-f-G-U-C");
    assert_eq!(
        relayed.detail.contact().unwrap().callsign.as_deref(),
        Some("OTAKRS-LAB")
    );
    assert!(decoder.next().is_none());
}

#[test]
fn greeting_roundtrips_through_our_writer() {
    let greeting = event("takserver_59_greeting.xml");
    let reparsed = Event::from_xml(&greeting.to_xml()).unwrap();
    assert_eq!(reparsed.time, greeting.time);
    assert_eq!(classify(&reparsed), Some(Control::VersionOffer(vec![1])));
}
