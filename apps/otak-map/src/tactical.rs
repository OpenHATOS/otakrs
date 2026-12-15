//! Tactical desktop helpers bridging `otak-map` with `otak-client`, MIL-STD-2525 symbol
//! classification, self-SA emission, and data package export.

use crate::live::{LiveFeed, LiveUnit};
use otak_client::{ClientState, IngestOutcome};
use otak_cot::{CotTime, Detail, Element, Event, Point};
use otak_datapkg::{ContentEntry, DataPackage, Manifest};

/// MIL-STD-2525 affiliation frame category derived from a `CoT` atom type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affiliation {
    Friendly,
    Hostile,
    Neutral,
    Unknown,
}

impl Affiliation {
    /// Standard 2525 fill hex color.
    #[must_use]
    pub const fn hex_color(self) -> &'static str {
        match self {
            Self::Friendly => "#80E0FF",
            Self::Hostile => "#FF8080",
            Self::Neutral => "#AAFFAA",
            Self::Unknown => "#FFFF80",
        }
    }
}

/// Minimal SVG symbol descriptor for rendering 2525 badges (ready for `resvg` or canvas).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolBadge {
    pub affiliation: Affiliation,
    pub dimension: char,
    pub svg: String,
}

/// Classify a `CoT` type (for example `a-f-G-U-C`) into a MIL-STD-2525 [`SymbolBadge`].
#[must_use]
pub fn classify_2525(cot_type: &str) -> SymbolBadge {
    let mut parts = cot_type.split('-');
    let _atom = parts.next();
    let aff = match parts.next() {
        Some("f" | "a") => Affiliation::Friendly,
        Some("h" | "s" | "j" | "k") => Affiliation::Hostile,
        Some("n") => Affiliation::Neutral,
        _ => Affiliation::Unknown,
    };
    let dimension = parts
        .next()
        .and_then(|s| s.chars().next())
        .unwrap_or('G')
        .to_ascii_uppercase();
    let fill = aff.hex_color();
    let shape = match aff {
        Affiliation::Friendly => format!(
            r##"<rect x="4" y="8" width="24" height="16" fill="{fill}" stroke="#000" stroke-width="2"/>"##
        ),
        Affiliation::Hostile => format!(
            r##"<polygon points="16,2 30,16 16,30 2,16" fill="{fill}" stroke="#000" stroke-width="2"/>"##
        ),
        Affiliation::Neutral => format!(
            r##"<rect x="6" y="6" width="20" height="20" fill="{fill}" stroke="#000" stroke-width="2"/>"##
        ),
        Affiliation::Unknown => format!(
            r##"<circle cx="16" cy="16" r="12" fill="{fill}" stroke="#000" stroke-width="2"/>"##
        ),
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">{shape}<text x="16" y="20" text-anchor="middle" font-size="10" fill="#000">{dimension}</text></svg>"##
    );
    SymbolBadge {
        affiliation: aff,
        dimension,
        svg,
    }
}

/// Parameters for generating a self-SA position report (manual position or `gpsd` fix).
#[derive(Debug, Clone, Copy)]
pub struct SelfPosition<'a> {
    pub uid: &'a str,
    pub callsign: &'a str,
    pub team: &'a str,
    pub role: &'a str,
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub now: CotTime,
    pub stale_secs: i64,
}

/// Construct a friendly ground self-SA `CoT` event (`a-f-G-U-C`) from a local position fix.
#[must_use]
pub fn self_sa_event(pos: &SelfPosition<'_>) -> Event {
    let stale = CotTime::from_unix_ms(pos.now.unix_ms() + pos.stale_secs.saturating_mul(1_000))
        .unwrap_or(pos.now);
    Event {
        version: "2.0".into(),
        uid: pos.uid.into(),
        cot_type: "a-f-G-U-C".into(),
        how: "m-g".into(),
        time: pos.now,
        start: pos.now,
        stale,
        point: Point {
            lat: pos.lat,
            lon: pos.lon,
            hae: pos.hae,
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
                    attrs: vec![("callsign".into(), pos.callsign.into())],
                    inner_xml: String::new(),
                },
                Element {
                    name: "__group".into(),
                    attrs: vec![
                        ("name".into(), pos.team.into()),
                        ("role".into(), pos.role.into()),
                    ],
                    inner_xml: String::new(),
                },
            ],
        },
    }
}

/// Ingest a `CoT` event into shared [`ClientState`] and mirror active SA units into [`LiveFeed`].
pub fn ingest_shared(
    state: &mut ClientState,
    feed: &mut LiveFeed,
    event: &Event,
    now: CotTime,
) -> IngestOutcome {
    let outcome = state.ingest(event, now);
    if let IngestOutcome::UnitUpdated(ref uid) = outcome
        && let Some(unit) = state.units().get(uid)
    {
        feed.units.insert(
            uid.clone(),
            LiveUnit {
                uid: unit.uid.clone(),
                callsign: unit.callsign.clone(),
                cot_type: unit.cot_type.clone(),
                lat: unit.lat,
                lon: unit.lon,
                stale: unit.stale_ms,
                group: unit.team.clone(),
                role: unit.role.clone(),
                course_deg: None,
                speed_mps: None,
                battery_pct: None,
                trail: vec![otak_cot::Vertex {
                    lat: unit.lat,
                    lon: unit.lon,
                }],
            },
        );
    }
    outcome
}

/// Export a set of `CoT` marker events into a TAK `.zip` [`DataPackage`].
///
/// # Errors
/// Returns an [`otak_datapkg::DataPkgError`] if ZIP serialization fails.
pub fn export_markers_datapkg(
    pkg_uid: &str,
    pkg_name: &str,
    markers: &[Event],
) -> Result<Vec<u8>, otak_datapkg::DataPkgError> {
    let mut contents = Vec::with_capacity(markers.len());
    let mut files = Vec::with_capacity(markers.len());
    for (idx, ev) in markers.iter().enumerate() {
        let entry = format!("markers/marker-{idx}.cot");
        contents.push(ContentEntry {
            zip_entry: entry.clone(),
            ignore: false,
        });
        files.push((entry, ev.to_xml().into_bytes()));
    }
    let pkg = DataPackage {
        manifest: Manifest {
            uid: pkg_uid.into(),
            name: pkg_name.into(),
            on_receive_delete: false,
            contents,
        },
        files,
    };
    pkg.write_zip()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_2525_affiliations_and_generates_svg() {
        let f = classify_2525("a-f-G-U-C");
        assert_eq!(f.affiliation, Affiliation::Friendly);
        assert_eq!(f.dimension, 'G');
        assert!(f.svg.contains("<rect"));

        let h = classify_2525("a-h-A-M-F");
        assert_eq!(h.affiliation, Affiliation::Hostile);
        assert_eq!(h.dimension, 'A');
        assert!(h.svg.contains("<polygon"));

        let n = classify_2525("a-n-S-X");
        assert_eq!(n.affiliation, Affiliation::Neutral);
        assert_eq!(n.dimension, 'S');

        let u = classify_2525("a-u-U");
        assert_eq!(u.affiliation, Affiliation::Unknown);
        assert!(u.svg.contains("<circle"));
    }

    #[test]
    fn self_sa_round_trips_and_syncs_via_client_state() {
        let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
        let ev = self_sa_event(&SelfPosition {
            uid: "SELF-MAP-1",
            callsign: "MAP-ALPHA",
            team: "Cyan",
            role: "Team Lead",
            lat: 38.8977,
            lon: -77.0365,
            hae: 20.0,
            now,
            stale_secs: 60,
        });
        let parsed = Event::from_xml(&ev.to_xml()).expect("roundtrip");
        assert_eq!(parsed.uid, "SELF-MAP-1");

        let mut state = ClientState::new("LOCAL", "LOCAL");
        let mut feed = LiveFeed::default();
        let outcome = ingest_shared(&mut state, &mut feed, &parsed, now);
        assert_eq!(outcome, IngestOutcome::UnitUpdated("SELF-MAP-1".into()));
        assert_eq!(feed.units["SELF-MAP-1"].callsign, "MAP-ALPHA");
        assert_eq!(feed.units["SELF-MAP-1"].group.as_deref(), Some("Cyan"));
    }

    #[test]
    fn exports_markers_into_valid_data_package() {
        let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
        let ev = self_sa_event(&SelfPosition {
            uid: "M-1",
            callsign: "CP-1",
            team: "Blue",
            role: "HQ",
            lat: 38.9,
            lon: -77.0,
            hae: 0.0,
            now,
            stale_secs: 300,
        });
        let zip = export_markers_datapkg("pkg-1", "Map Markers", &[ev]).expect("zip");
        let pkg = DataPackage::read_zip(&zip).expect("read_zip");
        assert_eq!(pkg.manifest.uid, "pkg-1");
        assert_eq!(pkg.files.len(), 1);
        let xml = std::str::from_utf8(&pkg.files[0].1).expect("utf8");
        assert!(xml.contains("M-1"));
    }
}
