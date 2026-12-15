//! TAK emergency beacons (`b-a-o-*`) and operator alert inbox.

use otak_cot::{CotTime, Detail, Element, Event, Point, Vertex};

/// Standard TAK emergency beacon categories (`b-a-o-*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmergencyKind {
    Alert911,
    TroopsInContact,
    RingTheBell,
    Cancel,
}

impl EmergencyKind {
    /// Wire `CoT` type code.
    #[must_use]
    pub const fn cot_type(self) -> &'static str {
        match self {
            Self::Alert911 => "b-a-o-tbl",
            Self::TroopsInContact => "b-a-o-opn",
            Self::RingTheBell => "b-a-o-pan",
            Self::Cancel => "b-a-o-can",
        }
    }

    /// TAK `<emergency type="...">` label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Alert911 => "911 Alert",
            Self::TroopsInContact => "Troops in Contact",
            Self::RingTheBell => "Ring the Bell",
            Self::Cancel => "Cancel",
        }
    }
}

/// One emergency alert tracked in the operator inbox.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertItem {
    pub uid: String,
    pub callsign: String,
    pub kind_label: String,
    pub lat: f64,
    pub lon: f64,
    pub acknowledged: bool,
    pub cancelled: bool,
}

/// Operator inbox for incoming and locally triggered TAK emergency beacons.
#[derive(Debug, Default, Clone)]
pub struct AlertInbox {
    pub items: Vec<AlertItem>,
    pub active_beacon_uid: Option<String>,
}

impl AlertInbox {
    /// Ingest a `CoT` event if it is an emergency beacon (`b-a-o-*`).
    pub fn ingest(&mut self, event: &Event) -> bool {
        if !event.cot_type.starts_with("b-a-o-") {
            return false;
        }
        let emerg = event.detail.get("emergency");
        let is_cancel = event.cot_type == "b-a-o-can"
            || emerg.is_some_and(|el| {
                el.attrs
                    .iter()
                    .any(|(k, v)| k == "cancel" && v.eq_ignore_ascii_case("true"))
            });
        if is_cancel {
            for item in &mut self.items {
                if item.uid == event.uid {
                    item.cancelled = true;
                }
            }
            if self.active_beacon_uid.as_deref() == Some(event.uid.as_str()) {
                self.active_beacon_uid = None;
            }
            return true;
        }
        let callsign = event
            .detail
            .contact()
            .and_then(|c| c.callsign)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| event.uid.clone());
        let kind_label = emerg
            .and_then(|el| {
                el.attrs
                    .iter()
                    .find(|(k, _)| k == "type")
                    .map(|(_, v)| v.clone())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| event.cot_type.clone());
        if let Some(existing) = self.items.iter_mut().find(|i| i.uid == event.uid) {
            existing.callsign = callsign;
            existing.kind_label = kind_label;
            existing.lat = event.point.lat;
            existing.lon = event.point.lon;
            existing.cancelled = false;
        } else {
            self.items.push(AlertItem {
                uid: event.uid.clone(),
                callsign,
                kind_label,
                lat: event.point.lat,
                lon: event.point.lon,
                acknowledged: false,
                cancelled: false,
            });
        }
        true
    }

    /// Number of active, uncancelled, unacknowledged emergency alerts.
    #[must_use]
    pub fn unacknowledged_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| !item.cancelled && !item.acknowledged)
            .count()
    }

    /// Mark an alert as acknowledged.
    pub fn acknowledge(&mut self, uid: &str) {
        if let Some(item) = self.items.iter_mut().find(|i| i.uid == uid) {
            item.acknowledged = true;
        }
    }

    /// Remove acknowledged or cancelled alerts from the inbox.
    pub fn clear_resolved(&mut self) {
        self.items
            .retain(|item| !item.acknowledged && !item.cancelled);
    }
}

/// Build a TAK emergency beacon `CoT` event (`b-a-o-*`).
#[must_use]
pub fn emergency_event(
    uid: &str,
    callsign: &str,
    kind: EmergencyKind,
    pos: Vertex,
    now: CotTime,
) -> Event {
    let stale = CotTime::from_unix_ms(now.unix_ms() + 600_000).unwrap_or(now);
    let emergency_attrs = if kind == EmergencyKind::Cancel {
        vec![("cancel".into(), "true".into())]
    } else {
        vec![("type".into(), kind.label().into())]
    };
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: kind.cot_type().into(),
        how: "h-g-i-g-o".into(),
        time: now,
        start: now,
        stale,
        point: Point {
            lat: pos.lat,
            lon: pos.lon,
            hae: 0.0,
            ce: 10.0,
            le: 10.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail {
            elements: vec![
                Element {
                    name: "contact".into(),
                    attrs: vec![("callsign".into(), callsign.into())],
                    inner_xml: String::new(),
                },
                Element {
                    name: "emergency".into(),
                    attrs: emergency_attrs,
                    inner_xml: callsign.into(),
                },
            ],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emergency_beacon_round_trips_and_cancels_in_inbox() {
        let now = CotTime::from_unix_ms(5_000).unwrap();
        let pos = Vertex {
            lat: 38.8977,
            lon: -77.0365,
        };
        let ev = emergency_event("emerg-1", "ALPHA-1", EmergencyKind::Alert911, pos, now);
        assert_eq!(ev.cot_type, "b-a-o-tbl");

        let mut inbox = AlertInbox::default();
        assert!(inbox.ingest(&ev));
        assert_eq!(inbox.unacknowledged_count(), 1);
        assert_eq!(inbox.items[0].kind_label, "911 Alert");

        inbox.acknowledge("emerg-1");
        assert_eq!(inbox.unacknowledged_count(), 0);

        let cancel = emergency_event("emerg-1", "ALPHA-1", EmergencyKind::Cancel, pos, now);
        assert!(inbox.ingest(&cancel));
        assert!(inbox.items[0].cancelled);

        inbox.clear_resolved();
        assert_eq!(inbox.items, Vec::new());
    }
}
