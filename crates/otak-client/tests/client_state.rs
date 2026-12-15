use otak_client::{ClientState, IngestOutcome, SessionState, Transport};
use otak_cot::{CotTime, Detail, Element, Event, Point};
use std::collections::VecDeque;

struct MockTransport {
    inbound: VecDeque<Event>,
    outbound: Vec<Event>,
}

impl Transport for MockTransport {
    type Error = ();

    fn send(&mut self, event: &Event) -> Result<(), Self::Error> {
        self.outbound.push(event.clone());
        Ok(())
    }

    fn poll_recv(&mut self) -> Result<Option<Event>, Self::Error> {
        Ok(self.inbound.pop_front())
    }
}

fn make_event(uid: &str, cot_type: &str, stale_ms: i64, elements: Vec<Element>) -> Event {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: cot_type.into(),
        how: "m-g".into(),
        time: now,
        start: now,
        stale: CotTime::from_unix_ms(stale_ms).expect("stale"),
        point: Point {
            lat: 38.8977,
            lon: -77.0365,
            hae: 15.0,
            ce: 5.0,
            le: 5.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail { elements },
    }
}

#[test]
fn session_lifecycle_transitions() {
    let mut state = ClientState::new("SELF-1", "ALPHA-1");
    assert_eq!(state.session, SessionState::Disconnected);

    state.begin_connect();
    assert_eq!(state.session, SessionState::Connecting);

    state.on_connected(Some("TAK-SERVER-1".into()));
    assert_eq!(
        state.session,
        SessionState::Connected {
            server_uid: Some("TAK-SERVER-1".into())
        }
    );

    state.on_reconnecting();
    assert_eq!(state.session, SessionState::Reconnecting { attempt: 1 });
    state.on_reconnecting();
    assert_eq!(state.session, SessionState::Reconnecting { attempt: 2 });

    state.on_disconnected();
    assert_eq!(state.session, SessionState::Disconnected);
}

#[test]
fn ingests_sa_markers_chat_and_prunes_stale() {
    let mut state = ClientState::new("SELF-1", "ALPHA-1");
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("now");

    let sa = make_event(
        "UNIT-1",
        "a-f-G-U-C",
        1_700_000_060_000,
        vec![
            Element {
                name: "contact".into(),
                attrs: vec![("callsign".into(), "BRAVO-2".into())],
                inner_xml: String::new(),
            },
            Element {
                name: "__group".into(),
                attrs: vec![
                    ("name".into(), "Cyan".into()),
                    ("role".into(), "Team Lead".into()),
                ],
                inner_xml: String::new(),
            },
        ],
    );
    let pin = make_event(
        "PIN-1",
        "b-m-p-s-m",
        1_700_000_030_000,
        vec![Element {
            name: "contact".into(),
            attrs: vec![("callsign".into(), "LZ-North".into())],
            inner_xml: String::new(),
        }],
    );
    let chat = make_event(
        "CHAT-1",
        "b-t-f",
        1_700_000_300_000,
        vec![
            Element {
                name: "__chat".into(),
                attrs: vec![
                    ("chatroom".into(), "All Chat Rooms".into()),
                    ("senderCallsign".into(), "BRAVO-2".into()),
                ],
                inner_xml: String::new(),
            },
            Element {
                name: "remarks".into(),
                attrs: vec![],
                inner_xml: "On station".into(),
            },
        ],
    );

    let mut transport = MockTransport {
        inbound: VecDeque::from([sa, pin, chat]),
        outbound: Vec::new(),
    };
    let outcomes = state.drive_transport(&mut transport, now).expect("drive");
    assert_eq!(
        outcomes,
        vec![
            IngestOutcome::UnitUpdated("UNIT-1".into()),
            IngestOutcome::MarkerUpdated("PIN-1".into()),
            IngestOutcome::ChatReceived {
                room: "All Chat Rooms".into(),
                uid: "CHAT-1".into()
            }
        ]
    );

    assert_eq!(state.units()["UNIT-1"].callsign, "BRAVO-2");
    assert_eq!(state.units()["UNIT-1"].team.as_deref(), Some("Cyan"));
    assert_eq!(state.markers()["PIN-1"].label, "LZ-North");
    assert_eq!(state.total_unread(), 1);
    state.mark_room_read("All Chat Rooms");
    assert_eq!(state.total_unread(), 0);

    // Advance clock past pin stale (30s), before unit stale (60s)
    let r1 = state.prune_stale(CotTime::from_unix_ms(1_700_000_040_000).expect("t1"));
    assert_eq!(r1.expired_markers, vec!["PIN-1"]);
    assert_eq!(r1.expired_units, Vec::<String>::new());

    // Advance clock past unit stale (60s)
    let r2 = state.prune_stale(CotTime::from_unix_ms(1_700_000_070_000).expect("t2"));
    assert_eq!(r2.expired_units, vec!["UNIT-1"]);
    assert!(state.units().is_empty());
    assert!(state.markers().is_empty());
}
