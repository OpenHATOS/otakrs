//! Object inspector: edit metadata, move pins/drawings, and emit TAK `t-x-d-d` delete events.

use otak_cot::{CotTime, Detail, Drawing, Element, Event, Feature, Pin, Point, Vertex};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const MAX_LAT: f64 = 85.051_128_779_806_6;

/// Editable metadata attached to a shared map object (pin, line, or polygon).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ObjectMetadata {
    pub name: String,
    pub remarks: String,
    pub affiliation: String,
}

/// Tracks local metadata edits and tombstoned (deleted) object UIDs.
#[derive(Debug, Default)]
pub struct ObjectStore {
    pub metadata: HashMap<Uuid, ObjectMetadata>,
    pub deleted: HashSet<Uuid>,
}

impl ObjectStore {
    /// Get mutable metadata for `uid`, initializing defaults on first access.
    pub fn entry_mut(&mut self, uid: Uuid) -> &mut ObjectMetadata {
        self.metadata.entry(uid).or_insert_with(|| ObjectMetadata {
            name: String::new(),
            remarks: String::new(),
            affiliation: "Friendly".into(),
        })
    }

    /// Mark `uid` as deleted locally so subsequent archive syncs do not resurrect it.
    pub fn mark_deleted(&mut self, uid: Uuid) {
        self.deleted.insert(uid);
        self.metadata.remove(&uid);
    }

    /// Returns true if `uid` has been deleted.
    #[must_use]
    pub fn is_deleted(&self, uid: Uuid) -> bool {
        self.deleted.contains(&uid)
    }
}

/// Extract the UUID of a [`Feature`].
#[must_use]
pub fn feature_uid(feature: &Feature) -> Uuid {
    feature.anchor().uid
}

/// Move a pin to `new_anchor`, or translate all vertices of a drawing so its anchor moves to `new_anchor`.
///
/// Returns `false` if the target coordinates are non-finite or out of Web Mercator bounds.
pub fn move_feature(feature: &mut Feature, new_anchor: Vertex) -> bool {
    if !new_anchor.lat.is_finite()
        || !new_anchor.lon.is_finite()
        || new_anchor.lat.abs() > MAX_LAT
        || new_anchor.lon.abs() > 180.0
    {
        return false;
    }
    let uid = feature.anchor().uid;
    let kind = feature.kind();
    match feature {
        Feature::Pin(pin) => {
            pin.lat = new_anchor.lat;
            pin.lon = new_anchor.lon;
            true
        }
        Feature::Drawing(drawing) => {
            let Some(first) = drawing.vertices().first().copied() else {
                return false;
            };
            let dlat = new_anchor.lat - first.lat;
            let dlon = new_anchor.lon - first.lon;
            let shifted: Vec<Vertex> = drawing
                .vertices()
                .iter()
                .map(|v| Vertex {
                    lat: (v.lat + dlat).clamp(-MAX_LAT, MAX_LAT),
                    lon: ((v.lon + dlon + 180.0).rem_euclid(360.0)) - 180.0,
                })
                .collect();
            if let Some(updated) = Drawing::new(uid, kind, shifted) {
                *drawing = updated;
                true
            } else {
                false
            }
        }
    }
}

/// Build a TAK `t-x-d-d` delete `CoT` event for `target_uid`.
#[must_use]
pub fn delete_event(target_uid: Uuid, now: CotTime) -> Event {
    let stale = CotTime::from_unix_ms(now.unix_ms() + 60_000).unwrap_or(now);
    Event {
        version: "2.0".into(),
        uid: Uuid::new_v4().to_string(),
        cot_type: "t-x-d-d".into(),
        how: "h-g-i-g-o".into(),
        time: now,
        start: now,
        stale,
        point: Point {
            lat: 0.0,
            lon: 0.0,
            hae: 0.0,
            ce: 9_999_999.0,
            le: 9_999_999.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail {
            elements: vec![Element {
                name: "link".into(),
                attrs: vec![
                    ("uid".into(), target_uid.to_string()),
                    ("type".into(), "none".into()),
                    ("relation".into(), "none".into()),
                ],
                inner_xml: String::new(),
            }],
        },
    }
}

/// Build an updated `CoT` event for `feature` carrying editable name and remarks metadata.
#[must_use]
pub fn update_event(feature: &Feature, meta: &ObjectMetadata, now: CotTime) -> Event {
    let anchor: Pin = feature.anchor();
    let stale = CotTime::from_unix_ms(now.unix_ms() + 3_600_000).unwrap_or(now);
    let cot_type = match feature {
        Feature::Pin(_) => match meta.affiliation.as_str() {
            "Hostile" => "a-h-G",
            "Neutral" => "a-n-G",
            "Unknown" => "a-u-G",
            _ => "b-m-p-s-p-i",
        },
        Feature::Drawing(_) => "u-d-f",
    };
    let mut elements = Vec::new();
    if !meta.name.trim().is_empty() {
        elements.push(Element {
            name: "contact".into(),
            attrs: vec![("callsign".into(), meta.name.trim().to_owned())],
            inner_xml: String::new(),
        });
    }
    if !meta.remarks.trim().is_empty() {
        elements.push(Element {
            name: "remarks".into(),
            attrs: vec![],
            inner_xml: meta.remarks.trim().to_owned(),
        });
    }
    if let Feature::Drawing(d) = feature {
        for v in d.vertices() {
            elements.push(Element {
                name: "link".into(),
                attrs: vec![("point".into(), format!("{},{}", v.lat, v.lon))],
                inner_xml: String::new(),
            });
        }
    }
    Event {
        version: "2.0".into(),
        uid: anchor.uid.to_string(),
        cot_type: cot_type.into(),
        how: "h-e".into(),
        time: now,
        start: now,
        stale,
        point: Point {
            lat: anchor.lat,
            lon: anchor.lon,
            hae: 0.0,
            ce: 9_999_999.0,
            le: 9_999_999.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail { elements },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otak_cot::Kind;

    #[test]
    fn moves_pin_and_translates_polygon() {
        let mut pin = Feature::Pin(Pin {
            uid: Uuid::new_v4(),
            lat: 38.9,
            lon: -77.0,
        });
        assert!(move_feature(
            &mut pin,
            Vertex {
                lat: 39.5,
                lon: -76.5
            }
        ));
        assert!((pin.anchor().lat - 39.5).abs() < 1e-6);

        let poly = Drawing::new(
            Uuid::new_v4(),
            Kind::Polygon,
            vec![
                Vertex {
                    lat: 10.0,
                    lon: 20.0,
                },
                Vertex {
                    lat: 10.0,
                    lon: 21.0,
                },
                Vertex {
                    lat: 11.0,
                    lon: 20.5,
                },
            ],
        )
        .expect("poly");
        let mut feat = Feature::Drawing(poly);
        assert!(move_feature(
            &mut feat,
            Vertex {
                lat: 12.0,
                lon: 25.0
            }
        ));
        assert!((feat.anchor().lat - 12.0).abs() < 1e-6);
        assert!((feat.anchor().lon - 25.0).abs() < 1e-6);
    }

    #[test]
    fn emits_valid_delete_and_update_cot_events() {
        let uid = Uuid::new_v4();
        let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");

        let del = delete_event(uid, now);
        let del_xml = del.to_xml();
        let parsed_del = Event::from_xml(&del_xml).expect("parse del");
        assert_eq!(parsed_del.cot_type, "t-x-d-d");
        assert!(del_xml.contains(&uid.to_string()));

        let feat = Feature::Pin(Pin {
            uid,
            lat: 38.9,
            lon: -77.0,
        });
        let meta = ObjectMetadata {
            name: "CP-Bravo".into(),
            remarks: "Rally point".into(),
            affiliation: "Hostile".into(),
        };
        let upd = update_event(&feat, &meta, now);
        let upd_xml = upd.to_xml();
        let parsed_upd = Event::from_xml(&upd_xml).expect("parse upd");
        assert_eq!(parsed_upd.cot_type, "a-h-G");
        assert!(upd_xml.contains("CP-Bravo"));
        assert!(upd_xml.contains("Rally point"));
    }
}
