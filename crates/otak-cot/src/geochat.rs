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
                inner_xml: format!("<chatroom name=\"{chatroom}\" uid=\"{chatroom}\"/>"),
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
                inner_xml: text.to_owned(),
            },
        ],
    };
    event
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
}
