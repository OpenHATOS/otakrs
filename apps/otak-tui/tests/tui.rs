use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use otak_cot::{CotTime, Detail, Element, Event, Point};
use otak_tui::{Tab, TuiApp, render};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn make_event(uid: &str, cot_type: &str, elements: Vec<Element>) -> Event {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: cot_type.into(),
        how: "m-g".into(),
        time: now,
        start: now,
        stale: CotTime::from_unix_ms(1_700_000_300_000).expect("s"),
        point: Point {
            lat: 38.8977,
            lon: -77.0365,
            hae: 10.0,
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
fn renders_all_five_tabs_and_handles_navigation() {
    let mut app = TuiApp::new("SELF-1", "ALPHA-1", "tak.example:8089");
    app.client.on_connected(Some("TAK-SRV".into()));
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("now");

    app.ingest_event(
        &make_event(
            "UNIT-1",
            "a-f-G-U-C",
            vec![Element {
                name: "contact".into(),
                attrs: vec![("callsign".into(), "BRAVO-2".into())],
                inner_xml: String::new(),
            }],
        ),
        now,
    );
    app.ingest_event(
        &make_event(
            "PIN-1",
            "b-m-p-s-m",
            vec![Element {
                name: "contact".into(),
                attrs: vec![("callsign".into(), "CP-Alpha".into())],
                inner_xml: String::new(),
            }],
        ),
        now,
    );
    app.ingest_event(
        &make_event(
            "CHAT-1",
            "b-t-f",
            vec![
                Element {
                    name: "__chat".into(),
                    attrs: vec![
                        ("chatroom".into(), "Ops".into()),
                        ("senderCallsign".into(), "BRAVO-2".into()),
                    ],
                    inner_xml: String::new(),
                },
                Element {
                    name: "remarks".into(),
                    attrs: vec![],
                    inner_xml: "Ready for move".into(),
                },
            ],
        ),
        now,
    );

    let backend = TestBackend::new(90, 20);
    let mut terminal = Terminal::new(backend).expect("term");

    // 1. Contacts tab
    terminal.draw(|f| render(&app, f)).expect("draw contacts");
    let text = buffer_text(&terminal);
    assert!(text.contains("Contacts (1)"));
    assert!(text.contains("BRAVO-2"));

    // 2. Markers tab
    app.handle_key(key(KeyCode::Char('2')));
    assert_eq!(app.tab, Tab::Markers);
    terminal.draw(|f| render(&app, f)).expect("draw markers");
    let text = buffer_text(&terminal);
    assert!(text.contains("Markers (1)"));
    assert!(text.contains("CP-Alpha"));

    // 3. GeoChat tab (also clears unread)
    assert_eq!(app.client.total_unread(), 1);
    app.handle_key(key(KeyCode::Char('3')));
    assert_eq!(app.tab, Tab::Chat);
    assert_eq!(app.client.total_unread(), 0);
    terminal.draw(|f| render(&app, f)).expect("draw chat");
    let text = buffer_text(&terminal);
    assert!(text.contains("Ready for move"));

    // 4. CoT Log tab
    app.handle_key(key(KeyCode::Char('4')));
    assert_eq!(app.tab, Tab::Log);
    terminal.draw(|f| render(&app, f)).expect("draw log");
    let text = buffer_text(&terminal);
    assert!(text.contains("CoT Log (3)"));
    assert!(text.contains("UNIT-1"));

    // 5. Connection tab
    app.handle_key(key(KeyCode::Char('5')));
    assert_eq!(app.tab, Tab::Connection);
    terminal.draw(|f| render(&app, f)).expect("draw conn");
    let text = buffer_text(&terminal);
    assert!(text.contains("tak.example:8089"));
    assert!(text.contains("TAK-SRV"));

    // Quit key
    app.handle_key(key(KeyCode::Char('q')));
    assert!(app.should_quit);
}
