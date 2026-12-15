//! `GeoChat` messages carried in `CoT` events.

use otak_cot::Event;
use std::collections::{BTreeSet, HashMap, HashSet};

/// One chat line shown in the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEntry {
    pub uid: String,
    pub from: String,
    pub room: String,
    pub peer: Option<String>,
    pub text: String,
    pub time_label: String,
    pub mine: bool,
}

/// Ordered chat history with duplicate suppression and an unread count.
#[derive(Debug, Default)]
pub struct ChatLog {
    pub entries: Vec<ChatEntry>,
    pub unread: usize,
    unread_rooms: HashMap<String, usize>,
    seen: HashSet<String>,
}

impl ChatLog {
    const MAX_ENTRIES: usize = 200;
    const MAX_TEXT: usize = 1024;

    /// Append an inbound `GeoChat` event. Returns true when it was new.
    #[allow(dead_code)]
    pub fn receive(&mut self, event: &Event, self_uid: &str) -> bool {
        self.receive_in_rooms(event, self_uid, &BTreeSet::new())
    }

    /// Append an inbound `GeoChat` event for `All`, direct `self_uid`, or any `joined_rooms`.
    pub fn receive_in_rooms(
        &mut self,
        event: &Event,
        self_uid: &str,
        joined_rooms: &BTreeSet<String>,
    ) -> bool {
        if event.cot_type != "b-t-f" || !self.seen.insert(event.uid.clone()) {
            return false;
        }
        let Some(chat) = event.detail.get("__chat") else {
            return false;
        };
        let chatroom = chat
            .attrs
            .iter()
            .find(|(name, _)| name == "chatroom")
            .map_or("All", |(_, value)| value.as_str());
        let from = chat
            .attrs
            .iter()
            .find(|(name, _)| name == "senderCallsign")
            .map_or("unknown", |(_, value)| value.as_str())
            .to_owned();
        let sender_uid = chat
            .attrs
            .iter()
            .find(|(name, _)| name == "senderUid")
            .map(|(_, value)| value.as_str())
            .or_else(|| {
                event
                    .detail
                    .get("link")
                    .and_then(|link| attr(link, "uid"))
                    .filter(|uid| !uid.is_empty())
            });
        let text = event
            .detail
            .get("remarks")
            .map_or_else(String::new, |remarks| plain_text(&remarks.inner_xml));
        let is_group_room = joined_rooms.contains(chatroom);
        if text.is_empty() || (chatroom != "All" && chatroom != self_uid && !is_group_room) {
            return false;
        }
        let mine = from == "OTAK-MAP";
        let peer_key = if chatroom == "All" {
            None
        } else if is_group_room {
            Some(chatroom.to_owned())
        } else {
            Some(sender_uid.unwrap_or(&from).to_owned())
        };
        if !mine {
            self.unread += 1;
            if let Some(key) = &peer_key {
                *self.unread_rooms.entry(key.clone()).or_default() += 1;
            }
        }
        self.entries.push(ChatEntry {
            uid: event.uid.clone(),
            from,
            room: chatroom.to_owned(),
            peer: peer_key,
            text: text.chars().take(Self::MAX_TEXT).collect(),
            time_label: format_utc_hms(event.time.unix_ms()),
            mine,
        });
        if self.entries.len() > Self::MAX_ENTRIES {
            self.entries.remove(0);
        }
        true
    }

    /// Append a message this client sent so relayed copies are ignored.
    pub fn push_mine(&mut self, event: &Event, room: &str, text: &str) {
        self.seen.insert(event.uid.clone());
        self.entries.push(ChatEntry {
            uid: event.uid.clone(),
            from: "OTAK-MAP".into(),
            room: room.to_owned(),
            peer: (room != "All").then(|| room.to_owned()),
            text: text.chars().take(Self::MAX_TEXT).collect(),
            time_label: format_utc_hms(event.time.unix_ms()),
            mine: true,
        });
        if self.entries.len() > Self::MAX_ENTRIES {
            self.entries.remove(0);
        }
    }

    pub fn clear_unread(&mut self) {
        self.unread = 0;
        self.unread_rooms.clear();
    }

    /// Unread direct messages addressed to `uid`.
    #[must_use]
    pub fn unread_for(&self, uid: &str) -> usize {
        self.unread_rooms.get(uid).copied().unwrap_or(0)
    }

    /// Clear unread direct messages addressed to `uid`.
    pub fn clear_unread_for(&mut self, uid: &str) {
        if let Some(count) = self.unread_rooms.remove(uid) {
            self.unread = self.unread.saturating_sub(count);
        }
    }

    /// Latest lines for one conversation: a peer room or `All` for broadcasts.
    pub fn recent_for(&self, room: Option<&str>, count: usize) -> Vec<&ChatEntry> {
        self.entries
            .iter()
            .filter(|entry| match room {
                Some(uid) => entry.peer.as_deref() == Some(uid) || entry.room == "All",
                None => entry.room == "All",
            })
            .rev()
            .take(count)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }
}

/// Format a Unix millisecond timestamp as `HH:MM:SS` UTC.
#[must_use]
pub fn format_utc_hms(unix_ms: i64) -> String {
    let total_secs = unix_ms.div_euclid(1_000).rem_euclid(86_400);
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

fn attr<'a>(element: &'a otak_cot::Element, name: &str) -> Option<&'a str> {
    element
        .attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Strip the small set of entities the remarks element may carry.
fn plain_text(inner: &str) -> String {
    let mut text = inner
        .replace("<![CDATA[", "")
        .replace("]]>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    text.truncate(ChatLog::MAX_TEXT);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbound(uid: &str, room: &str, from: &str, text: &str) -> Event {
        let now = otak_cot::CotTime::from_unix_ms(1_000).unwrap();
        let mut message = otak_cot::geochat::message(room, from, from, text, now);
        message.uid = uid.into();
        message
    }

    #[test]
    fn receives_broadcast_and_direct_messages_once() {
        let mut log = ChatLog::default();
        assert!(log.receive(&inbound("c1", "All", "PEER", "hello & hi"), "otak-map-gui"));
        assert!(!log.receive(&inbound("c1", "All", "PEER", "hello"), "otak-map-gui"));
        assert!(log.receive(
            &inbound("c2", "otak-map-gui", "PEER", "direct"),
            "otak-map-gui"
        ));
        assert!(!log.receive(
            &inbound("c3", "other-room", "PEER", "ignored"),
            "otak-map-gui"
        ));
        assert_eq!(log.unread, 2);
        assert_eq!(log.unread_for("PEER"), 1);
        log.clear_unread_for("otak-map-gui");
        assert_eq!(log.unread_for("PEER"), 1);
        log.clear_unread_for("PEER");
        assert_eq!(log.unread, 1);
        assert_eq!(log.unread_for("PEER"), 0);
        assert_eq!(log.entries[0].text, "hello & hi");
        assert_eq!(log.recent_for(None, 1).len(), 1);
    }

    #[test]
    fn receives_serialized_punctuation_and_unicode() {
        let text = "A & B <tag> café 日本語";
        let event = otak_cot::geochat::message(
            "All",
            "UNIT-A",
            "UNIT-A",
            text,
            otak_cot::CotTime::from_unix_ms(9).unwrap(),
        );
        let xml = event.to_xml();
        let parsed = otak_cot::Event::from_xml(&xml).expect("valid XML");
        let mut log = ChatLog::default();
        assert!(log.receive(&parsed, "otak-map-gui"));
        assert_eq!(log.entries[0].text, text);
    }

    #[test]
    fn recent_for_keeps_conversations_separate() {
        let mut log = ChatLog::default();
        assert!(log.receive(
            &inbound("r1", "otak-map-gui", "UNIT-A", "from a"),
            "otak-map-gui"
        ));
        assert!(log.receive(
            &inbound("r2", "otak-map-gui", "UNIT-B", "from b"),
            "otak-map-gui"
        ));
        assert!(log.receive(&inbound("r3", "All", "UNIT-A", "broadcast"), "otak-map-gui"));
        let a: Vec<&str> = log
            .recent_for(Some("UNIT-A"), 8)
            .iter()
            .map(|e| e.text.as_str())
            .collect();
        let b: Vec<&str> = log
            .recent_for(Some("UNIT-B"), 8)
            .iter()
            .map(|e| e.text.as_str())
            .collect();
        let all: Vec<&str> = log
            .recent_for(None, 8)
            .iter()
            .map(|e| e.text.as_str())
            .collect();
        assert_eq!(a, ["from a", "broadcast"]);
        assert_eq!(b, ["from b", "broadcast"]);
        assert_eq!(all, ["broadcast"]);
    }

    #[test]
    fn direct_unread_follows_sender_only() {
        let mut log = ChatLog::default();
        assert!(log.receive(
            &inbound("d1", "otak-map-gui", "UNIT-A", "a"),
            "otak-map-gui"
        ));
        assert!(log.receive(
            &inbound("d2", "otak-map-gui", "UNIT-B", "b"),
            "otak-map-gui"
        ));
        assert!(log.receive(&inbound("d3", "All", "UNIT-A", "broadcast"), "otak-map-gui"));
        assert_eq!(log.unread_for("UNIT-A"), 1);
        assert_eq!(log.unread_for("UNIT-B"), 1);
        assert_eq!(log.unread_for("All"), 0);
        log.clear_unread_for("UNIT-B");
        assert_eq!(log.unread_for("UNIT-A"), 1);
        assert_eq!(log.unread_for("UNIT-B"), 0);
        assert_eq!(log.unread, 2);
    }

    #[test]
    fn receives_joined_group_rooms_and_formats_timestamps() {
        let mut log = ChatLog::default();
        let rooms = BTreeSet::from(["Cyan".to_owned(), "Yellow".to_owned()]);
        assert!(log.receive_in_rooms(
            &inbound("g1", "Cyan", "UNIT-A", "team check"),
            "otak-map-gui",
            &rooms
        ));
        assert_eq!(log.unread_for("Cyan"), 1);
        let cyan = log.recent_for(Some("Cyan"), 8);
        assert_eq!(cyan.len(), 1);
        assert_eq!(cyan[0].text, "team check");
        assert_eq!(cyan[0].time_label, "00:00:01");
        assert_eq!(format_utc_hms(3_661_000), "01:01:01");
    }
}
