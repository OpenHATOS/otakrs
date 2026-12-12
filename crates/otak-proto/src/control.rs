//! TAK stream control messages: version negotiation and keepalive.

use otak_cot::{CotTime, Detail, Element, Event, Point};
use quick_xml::XmlVersion;
use quick_xml::events::Event as XmlEvent;
use quick_xml::reader::Reader;
use std::fmt::Write as _;

/// A classified control message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    VersionOffer(Vec<u32>),
    Request(u32),
    Response(bool),
    Ping,
    Pong,
}

const TAKP_V: &str = "t-x-takp-v";
const TAKP_Q: &str = "t-x-takp-q";
const TAKP_R: &str = "t-x-takp-r";
const PING: &str = "t-x-c-t";
const PONG: &str = "t-x-c-t-r";

fn control_event(uid: &str, cot_type: &str, how: &str, now: CotTime) -> Event {
    let mut event = Event::builder(uid, cot_type)
        .how(how)
        .time(now)
        .point(Point {
            lat: 0.0,
            lon: 0.0,
            hae: 0.0,
            ce: 999_999.0,
            le: 999_999.0,
        })
        .build()
        .unwrap_or_else(|_| unreachable!("control point is valid"));
    event.detail = Detail {
        elements: vec![Element {
            name: "TakControl".into(),
            attrs: Vec::new(),
            inner_xml: String::new(),
        }],
    };
    event
}

fn tak_control(mut event: Event, inner: &str) -> Event {
    if let Some(element) = event.detail.elements.first_mut() {
        element.inner_xml = inner.into();
    }
    event
}

/// Server greeting offering the supported versions.
#[must_use]
pub fn takp_v(server_uid: &str, supported: &[u32], now: CotTime) -> Event {
    let mut inner = String::new();
    for version in supported {
        let _ = write!(inner, "<TakProtocolSupport version=\"{version}\"/>");
    }
    tak_control(control_event(server_uid, TAKP_V, "m-g", now), &inner)
}

/// Client request for one version.
#[must_use]
pub fn takp_q(version: u32, now: CotTime) -> Event {
    tak_control(
        control_event("takp-q", TAKP_Q, "m-g", now),
        &format!("<TakRequest version=\"{version}\"/>"),
    )
}

/// Server response to a version request.
#[must_use]
pub fn takp_r(ok: bool, now: CotTime) -> Event {
    tak_control(
        control_event("takp-r", TAKP_R, "m-g", now),
        &format!("<TakResponse status=\"{ok}\"/>"),
    )
}

/// Client keepalive.
#[must_use]
pub fn ping(client_uid: &str, now: CotTime) -> Event {
    control_event(&format!("{client_uid}-ping"), PING, "h-g-i-g-o", now)
}

/// Keepalive reply.
#[must_use]
pub fn pong(now: CotTime) -> Event {
    control_event("pong", PONG, "m-g", now)
}

/// Identify a control message by type and detail.
#[must_use]
pub fn classify(event: &Event) -> Option<Control> {
    match event.cot_type.as_str() {
        TAKP_V => Some(Control::VersionOffer(versions(event))),
        TAKP_Q => Some(Control::Request(
            attribute(event, "TakRequest", "version").and_then(|value| value.parse().ok())?,
        )),
        TAKP_R => Some(Control::Response(matches!(
            attribute(event, "TakResponse", "status").as_deref(),
            Some("true" | "TRUE" | "True")
        ))),
        PING => Some(Control::Ping),
        PONG => Some(Control::Pong),
        _ => None,
    }
}

/// Read version attributes offered inside `<TakControl>`.
fn versions(event: &Event) -> Vec<u32> {
    let mut found = Vec::new();
    for element in &event.detail.elements {
        let wrapped = format!("<root>{}</root>", element.inner_xml);
        let mut reader = Reader::from_str(&wrapped);
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(XmlEvent::Empty(node) | XmlEvent::Start(node))
                    if node.local_name().as_ref() == b"TakProtocolSupport" =>
                {
                    if let Some(version) =
                        attribute_of(&node, "version").and_then(|value| value.parse().ok())
                    {
                        found.push(version);
                    }
                }
                Ok(XmlEvent::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    found
}

fn attribute(event: &Event, name: &str, attr: &str) -> Option<String> {
    for element in &event.detail.elements {
        let wrapped = format!("<root>{}</root>", element.inner_xml);
        let mut reader = Reader::from_str(&wrapped);
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf).ok()? {
                XmlEvent::Empty(node) | XmlEvent::Start(node)
                    if node.local_name().as_ref() == name.as_bytes() =>
                {
                    return attribute_of(&node, attr);
                }
                XmlEvent::Eof => break,
                _ => {}
            }
        }
    }
    None
}

fn attribute_of(start: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    start
        .try_get_attribute(name)
        .ok()
        .flatten()
        .and_then(|attr| attr.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(std::borrow::Cow::into_owned)
}
