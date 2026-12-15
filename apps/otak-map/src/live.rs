//! Live TAK presence shown on top of the shared archive.

use crate::Message;
use iced::futures::SinkExt;
use otak_cot::{Event, Point};
use otak_net::{ConnectionConfig, Identity, TlsConfig};
use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use std::time::Duration;

const MAX_TRAIL_POINTS: usize = 64;

/// One remote unit from a `CoT` position report.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveUnit {
    pub uid: String,
    pub callsign: String,
    pub cot_type: String,
    pub lat: f64,
    pub lon: f64,
    pub stale: i64,
    pub group: Option<String>,
    pub role: Option<String>,
    pub course_deg: Option<f64>,
    pub speed_mps: Option<f64>,
    pub battery_pct: Option<u8>,
    pub trail: Vec<otak_cot::Vertex>,
}

/// Latest position per UID.
#[derive(Debug, Default)]
pub struct LiveFeed {
    pub units: BTreeMap<String, LiveUnit>,
}

impl LiveFeed {
    /// Apply one event. Returns true when a unit was added or changed.
    pub fn apply(&mut self, event: &Event) -> bool {
        if event.uid.is_empty()
            || !event.cot_type.starts_with("a-")
            || !event.point.lat.is_finite()
            || !event.point.lon.is_finite()
            || event.point.lat.abs() > 90.
            || event.point.lon.abs() > 180.
        {
            return false;
        }
        let mut trail = self
            .units
            .get(&event.uid)
            .map_or_else(Vec::new, |prev| prev.trail.clone());
        let pos = otak_cot::Vertex {
            lat: event.point.lat,
            lon: event.point.lon,
        };
        if trail.last().copied() != Some(pos) {
            if trail.len() >= MAX_TRAIL_POINTS {
                trail.remove(0);
            }
            trail.push(pos);
        }
        let track = event.detail.get("track");
        let course_deg = track
            .and_then(|t| attr(t, "course"))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let speed_mps = track
            .and_then(|t| attr(t, "speed"))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let battery_pct = event
            .detail
            .get("status")
            .and_then(|s| attr(s, "battery"))
            .and_then(|v| v.parse::<u8>().ok());
        let unit = LiveUnit {
            uid: event.uid.clone(),
            callsign: event
                .detail
                .contact()
                .and_then(|contact| contact.callsign)
                .filter(|callsign| !callsign.is_empty())
                .unwrap_or_else(|| event.uid.clone()),
            cot_type: event.cot_type.clone(),
            lat: event.point.lat,
            lon: event.point.lon,
            stale: event.stale.unix_ms(),
            group: event
                .detail
                .get("__group")
                .and_then(|group| attr(group, "name")),
            role: event
                .detail
                .get("__group")
                .and_then(|group| attr(group, "role")),
            course_deg,
            speed_mps,
            battery_pct,
            trail,
        };
        let changed = self.units.get(&unit.uid) != Some(&unit);
        self.units.insert(unit.uid.clone(), unit);
        changed
    }

    /// Drop units whose stale time has passed.
    pub fn prune(&mut self, now_ms: i64) -> bool {
        let before = self.units.len();
        self.units.retain(|_, unit| unit.stale > now_ms);
        self.units.len() != before
    }
}

fn attr(element: &otak_cot::Element, name: &str) -> Option<String> {
    element
        .attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
        .filter(|value| !value.is_empty())
}

fn connection() -> Option<ConnectionConfig> {
    let address = env::var("OTAK_TAK").ok()?;
    let path = |name: &str| env::var_os(name).map(PathBuf::from);
    let ca = path("OTAK_TAK_CA");
    let cert = path("OTAK_TAK_CERT");
    let key = path("OTAK_TAK_KEY");
    let tls = (ca.is_some() || cert.is_some()).then(|| TlsConfig {
        server_name: env::var("OTAK_TAK_SERVER_NAME").ok(),
        ca,
        identity: match (cert, key) {
            (Some(cert_chain), Some(key)) => Some(Identity::Pem { cert_chain, key }),
            _ => None,
        },
    });
    Some(ConnectionConfig { address, tls })
}

fn self_marker() -> Event {
    let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
    let mut event = Event::builder("otak-map-gui", "a-f-G-U-C")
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
        .unwrap_or_else(|_| unreachable!("synthetic self marker is representable"));
    event.detail = otak_cot::Detail {
        elements: vec![
            otak_cot::Element {
                name: "contact".into(),
                attrs: vec![("callsign".into(), "OTAK-MAP".into())],
                inner_xml: String::new(),
            },
            otak_cot::Element {
                name: "__group".into(),
                attrs: vec![
                    ("name".into(), "Cyan".into()),
                    ("role".into(), "Team Member".into()),
                ],
                inner_xml: String::new(),
            },
        ],
    };
    event
}

/// Send one event on a short-lived connection.
pub async fn send_event(event: Event) -> Result<(), String> {
    let config = connection().ok_or("OTAK_TAK is not set")?;
    let mut connection = otak_net::connect(&config)
        .await
        .map_err(|error| error.to_string())?;
    connection
        .handshake(Duration::from_millis(900))
        .await
        .map_err(|error| error.to_string())?;
    connection
        .send(&event)
        .await
        .map_err(|error| error.to_string())?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    connection.close().await.map_err(|error| error.to_string())
}

/// Reconnecting live feed subscription.
pub fn feed() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(
        64,
        |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
            loop {
                if let Some(config) = connection()
                    && let Ok(mut connection) = otak_net::connect(&config).await
                {
                    let _ = connection.handshake(Duration::from_millis(900)).await;
                    let _ = connection.send(&self_marker()).await;
                    loop {
                        match connection.next().await {
                            Ok(payload) => {
                                if output
                                    .send(Message::Live(Box::new(payload.into_event())))
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            Err(_) => break,
                        }
                        let _ = connection.ping().await;
                    }
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::send_event;

    #[tokio::test]
    async fn sends_chat_when_otak_tak_is_configured() {
        if env::var("OTAK_TAK").is_err() {
            return;
        }
        let now = otak_cot::CotTime::now().expect("time");
        let event =
            otak_cot::geochat::message("All", "OTAK-MAP", "otak-map-gui", "gui send test", now);
        send_event(event).await.expect("chat send");
    }

    use super::*;
    use otak_cot::{CotTime, Detail, Element, Point};

    fn unit(uid: &str, callsign: &str, lat: f64, lon: f64, stale_ms: i64) -> Event {
        let mut event = Event::builder(uid, "a-f-G-U-C")
            .time(CotTime::from_unix_ms(0).unwrap())
            .point(Point {
                lat,
                lon,
                hae: 10.,
                ce: 10.,
                le: 10.,
            })
            .build()
            .unwrap();
        event.stale = CotTime::from_unix_ms(stale_ms).unwrap();
        event.detail = Detail {
            elements: vec![
                Element {
                    name: "contact".into(),
                    attrs: vec![("callsign".into(), callsign.into())],
                    inner_xml: String::new(),
                },
                Element {
                    name: "__group".into(),
                    attrs: vec![
                        ("name".into(), "Cyan".into()),
                        ("role".into(), "Team Member".into()),
                    ],
                    inner_xml: String::new(),
                },
            ],
        };
        event
    }

    #[test]
    fn one_marker_per_uid_and_moves_on_update() {
        let mut feed = LiveFeed::default();
        assert!(feed.apply(&unit("u1", "ALPHA", 10., 20., 2_000)));
        assert!(feed.apply(&unit("u1", "ALPHA", 11., 21., 3_000)));
        assert_eq!(feed.units.len(), 1);
        assert_eq!(feed.units["u1"].lat, 11.);
        assert_eq!(feed.units["u1"].callsign, "ALPHA");
    }

    #[test]
    fn prunes_only_stale_units() {
        let mut feed = LiveFeed::default();
        feed.apply(&unit("u1", "ALPHA", 10., 20., 2_000));
        feed.apply(&unit("u2", "BRAVO", 10., 20., 5_000));
        assert!(feed.prune(2_500));
        assert_eq!(feed.units.keys().collect::<Vec<_>>(), ["u2"]);
    }

    #[test]
    fn ignores_control_and_invalid_points() {
        let mut feed = LiveFeed::default();
        let mut ping = unit("p", "P", 0., 0., 1_000);
        ping.cot_type = "t-x-c-t".into();
        assert!(!feed.apply(&ping));
        let mut bad = unit("bad", "B", 0., 0., 1_000);
        bad.point.lat = f64::NAN;
        assert!(!feed.apply(&bad));
        assert_eq!(feed.units.len(), 0);
    }

    #[test]
    fn parses_telemetry_and_records_bounded_breadcrumbs() {
        let mut feed = LiveFeed::default();
        let mut ev = unit("u1", "ALPHA", 38.89, -77.04, 10_000);
        ev.detail.elements.push(Element {
            name: "track".into(),
            attrs: vec![
                ("course".into(), "135.5".into()),
                ("speed".into(), "12.4".into()),
            ],
            inner_xml: String::new(),
        });
        ev.detail.elements.push(Element {
            name: "status".into(),
            attrs: vec![("battery".into(), "82".into())],
            inner_xml: String::new(),
        });
        assert!(feed.apply(&ev));
        let u = &feed.units["u1"];
        assert_eq!(u.course_deg, Some(135.5));
        assert_eq!(u.speed_mps, Some(12.4));
        assert_eq!(u.battery_pct, Some(82));
        assert_eq!(u.trail.len(), 1);

        for i in 1..=70 {
            let next = unit(
                "u1",
                "ALPHA",
                38.89 + f64::from(i) * 0.001,
                -77.04,
                10_000 + i64::from(i),
            );
            feed.apply(&next);
        }
        assert_eq!(feed.units["u1"].trail.len(), MAX_TRAIL_POINTS);
    }
}
