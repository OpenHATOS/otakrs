// Control-message shapes follow the wiki Stream Negotiation standard.
use otak_cot::CotTime;
use otak_proto::{
    ClientNegotiator, Control, NegotiationStep, ProtocolVersion, ServerNegotiator, classify, ping,
    takp_q, takp_v,
};

fn now() -> CotTime {
    CotTime::from_unix_ms(1_797_008_400_000).unwrap()
}

fn fixture(name: &str) -> otak_cot::Event {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/cot/");
    otak_cot::Event::from_xml(&std::fs::read_to_string(format!("{path}{name}")).unwrap()).unwrap()
}

#[test]
fn classifies_control_messages() {
    assert_eq!(classify(&takp_q(1, now())), Some(Control::Request(1)));
    assert_eq!(
        classify(&fixture("takp_v_takserver.xml")),
        Some(Control::VersionOffer(vec![1]))
    );
    assert_eq!(classify(&fixture("atak_sa.xml")), None);
}

#[test]
fn handshake_reaches_v1_in_one_exchange() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    let mut server = ServerNegotiator::new(&[0, 1], "takserver");

    let greeting = server.greeting(now()).unwrap();
    let NegotiationStep::Send(request) = client.on_event(&greeting, now()) else {
        panic!("client must request v1");
    };
    let NegotiationStep::SendThenSwitch(response, ProtocolVersion::V1) =
        server.on_event(&request, now())
    else {
        panic!("server must accept v1");
    };
    assert_eq!(classify(&response), Some(Control::Response(true)));
    let NegotiationStep::Switch(ProtocolVersion::V1) = client.on_event(&response, now()) else {
        panic!("client must switch after the response bytes");
    };
    assert_eq!(client.version(), ProtocolVersion::V1);
    assert_eq!(server.version(), ProtocolVersion::V1);
}

#[test]
fn v0_only_server_keeps_client_on_v0() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    let greeting: otak_cot::Event = takp_v("takserver", &[0], now());
    assert_eq!(client.on_event(&greeting, now()), NegotiationStep::Consumed);
    assert_eq!(client.version(), ProtocolVersion::V0);
}

#[test]
fn non_control_events_pass_and_ping_gets_pong() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    let mut server = ServerNegotiator::new(&[1], "takserver");
    assert_eq!(
        client.on_event(&fixture("atak_sa.xml"), now()),
        NegotiationStep::Pass
    );
    assert_eq!(
        server.on_event(&fixture("atak_sa.xml"), now()),
        NegotiationStep::Pass
    );
    let NegotiationStep::Send(reply) = server.on_event(&ping("client-1", now()), now()) else {
        panic!("server must answer a ping");
    };
    assert_eq!(classify(&reply), Some(Control::Pong));
    assert_eq!(client.on_event(&reply, now()), NegotiationStep::Consumed);
}

#[test]
fn second_offer_is_ignored() {
    let mut client = ClientNegotiator::new(ProtocolVersion::V1);
    let offer = takp_v("s", &[1], now());
    assert!(matches!(
        client.on_event(&offer, now()),
        NegotiationStep::Send(_)
    ));
    assert_eq!(client.on_event(&offer, now()), NegotiationStep::Consumed);
}
