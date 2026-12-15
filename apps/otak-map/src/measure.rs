//! Range & bearing (R&B), route distance, polygon area, and geofence breach detection.

use otak_cot::Vertex;
use std::collections::HashSet;

const EARTH_RADIUS_M: f64 = 6_371_008.8;

/// Great-circle distance in meters between `a` and `b` using the Haversine formula.
#[must_use]
pub fn haversine_meters(a: Vertex, b: Vertex) -> f64 {
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlat = (b.lat - a.lat).to_radians();
    let dlon = (b.lon - a.lon).to_radians();
    let half_lat = (dlat / 2.0).sin();
    let half_lon = (dlon / 2.0).sin();
    let hav = half_lat * half_lat + lat1.cos() * lat2.cos() * half_lon * half_lon;
    2.0 * EARTH_RADIUS_M * hav.clamp(0.0, 1.0).sqrt().asin()
}

/// Initial forward azimuth (true bearing) in degrees `[0, 360)` from `a` to `b`.
#[must_use]
pub fn initial_bearing_deg(a: Vertex, b: Vertex) -> f64 {
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlon = (b.lon - a.lon).to_radians();
    let y = dlon.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    (y.atan2(x).to_degrees() + 360.0).rem_euclid(360.0)
}

/// Cumulative distance along a multi-waypoint route in meters.
#[must_use]
pub fn route_distance_meters(points: &[Vertex]) -> f64 {
    points
        .windows(2)
        .map(|seg| haversine_meters(seg[0], seg[1]))
        .sum()
}

/// Approximate geodesic polygon area in square meters (equirectangular local projection).
#[must_use]
pub fn polygon_area_sq_meters(ring: &[Vertex]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let mean_lat = (ring.iter().map(|v| v.lat).sum::<f64>() / ring.len() as f64).to_radians();
    let cos_lat = mean_lat.cos();
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let cur = ring[i];
        let next = ring[(i + 1) % ring.len()];
        let x1 = cur.lon.to_radians() * EARTH_RADIUS_M * cos_lat;
        let y1 = cur.lat.to_radians() * EARTH_RADIUS_M;
        let x2 = next.lon.to_radians() * EARTH_RADIUS_M * cos_lat;
        let y2 = next.lat.to_radians() * EARTH_RADIUS_M;
        sum += x1 * y2 - x2 * y1;
    }
    sum.abs() * 0.5
}

/// Format meters as `m` or `km`.
#[must_use]
pub fn format_distance(meters: f64) -> String {
    if meters >= 1_000.0 {
        format!("{:.2} km", meters / 1_000.0)
    } else {
        format!("{meters:.0} m")
    }
}

/// Format square meters as `m²` or `km²`.
#[must_use]
pub fn format_area(sq_meters: f64) -> String {
    if sq_meters >= 1_000_000.0 {
        format!("{:.2} km²", sq_meters / 1_000_000.0)
    } else {
        format!("{sq_meters:.0} m²")
    }
}

/// Ray-casting point-in-polygon check.
#[must_use]
pub fn point_in_polygon(point: Vertex, ring: &[Vertex]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let vi = ring[i];
        let vj = ring[j];
        let crosses = (vi.lat > point.lat) != (vj.lat > point.lat);
        if crosses {
            let denom = vj.lat - vi.lat;
            if denom.abs() > 1e-12 {
                let intersect_lon = (vj.lon - vi.lon) * (point.lat - vi.lat) / denom + vi.lon;
                if point.lon < intersect_lon {
                    inside = !inside;
                }
            }
        }
        j = i;
    }
    inside
}

/// Interactive range & bearing / route measurement tool state.
#[derive(Debug, Default, Clone)]
pub struct MeasureState {
    pub active: bool,
    pub points: Vec<Vertex>,
}

impl MeasureState {
    /// Human-readable summary of the current measurement line or route.
    #[must_use]
    pub fn summary(&self) -> String {
        match self.points.as_slice() {
            [] => "Measure: click start point".to_owned(),
            [_] => "Measure: click next point".to_owned(),
            [a, b] => {
                let dist = format_distance(haversine_meters(*a, *b));
                let brg = initial_bearing_deg(*a, *b);
                format!("R&B: {dist} @ {brg:05.1}°")
            }
            pts => {
                let total = format_distance(route_distance_meters(pts));
                let last_brg = initial_bearing_deg(pts[pts.len() - 2], pts[pts.len() - 1]);
                let area = format_area(polygon_area_sq_meters(pts));
                format!(
                    "Route ({} pts): {total} · last {last_brg:05.1}° · area {area}",
                    pts.len()
                )
            }
        }
    }
}

/// Geometric boundary for a geofence.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum GeofenceShape {
    Circle { center: Vertex, radius_m: f64 },
    Polygon(Vec<Vertex>),
}

impl GeofenceShape {
    #[must_use]
    pub fn contains(&self, point: Vertex) -> bool {
        match self {
            Self::Circle { center, radius_m } => haversine_meters(*center, point) <= *radius_m,
            Self::Polygon(ring) => point_in_polygon(point, ring),
        }
    }
}

/// Breach transition emitted when a tracked UID enters or exits a geofence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeofenceEvent {
    Entered { fence: String, uid: String },
    Exited { fence: String, uid: String },
}

/// Named geofence tracking which UIDs are currently inside.
#[derive(Debug, Clone)]
pub struct Geofence {
    pub name: String,
    pub shape: GeofenceShape,
    inside_uids: HashSet<String>,
}

/// Evaluates live unit positions against active geofences.
#[derive(Debug, Default, Clone)]
pub struct GeofenceMonitor {
    pub fences: Vec<Geofence>,
}

impl GeofenceMonitor {
    /// Register a circular geofence.
    #[allow(dead_code)]
    pub fn add_circle(&mut self, name: impl Into<String>, center: Vertex, radius_m: f64) {
        self.fences.push(Geofence {
            name: name.into(),
            shape: GeofenceShape::Circle { center, radius_m },
            inside_uids: HashSet::new(),
        });
    }

    /// Register a polygonal geofence.
    #[allow(dead_code)]
    pub fn add_polygon(&mut self, name: impl Into<String>, ring: Vec<Vertex>) {
        self.fences.push(Geofence {
            name: name.into(),
            shape: GeofenceShape::Polygon(ring),
            inside_uids: HashSet::new(),
        });
    }

    /// Evaluate `uid` at `pos`, returning any enter/exit transitions.
    pub fn evaluate(&mut self, uid: &str, pos: Vertex) -> Vec<GeofenceEvent> {
        let mut events = Vec::new();
        for fence in &mut self.fences {
            let now_inside = fence.shape.contains(pos);
            let was_inside = fence.inside_uids.contains(uid);
            if now_inside && !was_inside {
                fence.inside_uids.insert(uid.to_owned());
                events.push(GeofenceEvent::Entered {
                    fence: fence.name.clone(),
                    uid: uid.to_owned(),
                });
            } else if !now_inside && was_inside {
                fence.inside_uids.remove(uid);
                events.push(GeofenceEvent::Exited {
                    fence: fence.name.clone(),
                    uid: uid.to_owned(),
                });
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_distance_bearing_route_and_polygon_area() {
        let a = Vertex { lat: 0.0, lon: 0.0 };
        let north = Vertex { lat: 1.0, lon: 0.0 };
        let east = Vertex { lat: 0.0, lon: 1.0 };

        let d_n = haversine_meters(a, north);
        assert!((d_n - 111_195.0).abs() < 250.0, "got {d_n}");
        assert!((initial_bearing_deg(a, north) - 0.0).abs() < 0.1);
        assert!((initial_bearing_deg(a, east) - 90.0).abs() < 0.1);

        let route = route_distance_meters(&[a, north, east]);
        assert!(route > 250_000.0);

        let square = [
            Vertex { lat: 0.0, lon: 0.0 },
            Vertex {
                lat: 0.0,
                lon: 0.01,
            },
            Vertex {
                lat: 0.01,
                lon: 0.01,
            },
            Vertex {
                lat: 0.01,
                lon: 0.0,
            },
        ];
        let area = polygon_area_sq_meters(&square);
        assert!(area > 1_200_000.0 && area < 1_300_000.0, "got {area}");
    }

    #[test]
    fn geofence_monitor_detects_circle_and_polygon_enter_exit() {
        let mut mon = GeofenceMonitor::default();
        let center = Vertex {
            lat: 38.8977,
            lon: -77.0365,
        };
        mon.add_circle("HQ", center, 250.0);
        mon.add_polygon(
            "Sector-1",
            vec![
                Vertex {
                    lat: 38.89,
                    lon: -77.04,
                },
                Vertex {
                    lat: 38.89,
                    lon: -77.03,
                },
                Vertex {
                    lat: 38.90,
                    lon: -77.03,
                },
                Vertex {
                    lat: 38.90,
                    lon: -77.04,
                },
            ],
        );

        let ev_in = mon.evaluate("u1", center);
        assert_eq!(ev_in.len(), 2);
        assert_eq!(mon.evaluate("u1", center), Vec::new());

        let ev_out = mon.evaluate(
            "u1",
            Vertex {
                lat: 39.10,
                lon: -77.20,
            },
        );
        assert_eq!(ev_out.len(), 2);
        assert!(matches!(ev_out[0], GeofenceEvent::Exited { .. }));
    }
}
