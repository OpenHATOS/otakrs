//! `GeoChat` messages carried in `CoT` events.

use crate::{CotTime, Detail, Element, Event, Point};

/// Build a `GeoChat` event for a direct or broadcast message.
///
/// `chatroom` is `All` for a broadcast or the recipient UID for a direct message.
///
/// # Panics
///
/// Panics only if the synthetic chat point fails validation, which cannot happen.
#[must_use]
pub fn message(chatroom: &str, sender: &str, sender_uid: &str, text: &str, now: CotTime) -> Event {
    let uid = format!(
        "GeoChat.{sender}.{chatroom}.{}.{}",
        now.unix_ms(),
        text.len()
    );
    let mut event = Event::builder(&uid, "b-t-f")
        .how("h-g-i-g-o")
        .time(now)
        .point(Point {
            lat: 0.,
            lon: 0.,
            hae: 9_999_999.,
            ce: 9_999_999.,
            le: 9_999_999.,
        })
        .build()
        .unwrap_or_else(|_| unreachable!("chat point is representable"));
    event.detail = Detail {
        elements: vec![
            Element {
                name: "__chat".into(),
                attrs: vec![
                    ("parent".into(), "RootContactGroup".into()),
                    ("groupOwner".into(), "false".into()),
                    ("chatroom".into(), chatroom.to_owned()),
                    ("id".into(), chatroom.to_owned()),
                    ("senderCallsign".into(), sender.to_owned()),
                    ("senderUid".into(), sender_uid.to_owned()),
                ],
                inner_xml: format!(
                    "<chatroom name=\"{}\" uid=\"{}\"/>",
                    escape_attr(chatroom),
                    escape_attr(chatroom)
                ),
            },
            Element {
                name: "link".into(),
                attrs: vec![
                    ("uid".into(), sender_uid.to_owned()),
                    ("type".into(), "a-f-G-U-C".into()),
                    ("relation".into(), "p-p".into()),
                ],
                inner_xml: String::new(),
            },
            Element {
                name: "remarks".into(),
                attrs: vec![
                    ("source".into(), sender.to_owned()),
                    ("time".into(), now.to_string()),
                ],
                inner_xml: escape_text(text),
            },
        ],
    };
    event
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(value: &str) -> String {
    escape_text(value).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_geochat_detail() {
        let event = message(
            "otak-map-gui",
            "OTAK-MAP",
            "otak-map-gui",
            "ping",
            CotTime::from_unix_ms(5).unwrap(),
        );
        let xml = event.to_xml();
        assert!(xml.contains(r#"type="b-t-f""#));
        assert!(xml.contains(r#"chatroom="otak-map-gui""#));
        assert!(xml.contains(r#"senderCallsign="OTAK-MAP""#));
        assert!(xml.contains(r#"senderUid="otak-map-gui""#));
        assert!(xml.contains("<remarks"));
        assert!(xml.contains(">ping<"));
    }

    #[test]
    fn round_trips_punctuation_and_unicode() {
        let text = "A & B <tag> \"quoted\" café 日本語";
        let event = message(
            "All",
            "OTAK-MAP",
            "otak-map-gui",
            text,
            CotTime::from_unix_ms(7).unwrap(),
        );
        let xml = event.to_xml();
        let parsed = Event::from_xml(&xml).expect("valid GeoChat XML");
        assert_eq!(
            parsed.detail.get("remarks").unwrap().inner_xml,
            "A &amp; B &lt;tag&gt; \"quoted\" café 日本語"
        );
    }

    #[test]
    fn escapes_room_attribute() {
        let event = message(
            "A&B \"room\"",
            "OTAK-MAP",
            "otak-map-gui",
            "hi",
            CotTime::from_unix_ms(8).unwrap(),
        );
        let xml = event.to_xml();
        let parsed = Event::from_xml(&xml).expect("valid room XML");
        assert!(
            parsed
                .detail
                .get("__chat")
                .unwrap()
                .inner_xml
                .contains("name=\"A&amp;B &quot;room&quot;\"")
        );
    }
}
