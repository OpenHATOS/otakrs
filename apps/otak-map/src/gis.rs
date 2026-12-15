//! KML and `GeoJSON` overlay import, export, and visibility layer management.

use otak_cot::{Drawing, Feature, Kind, Pin, Vertex};
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

/// A named GIS overlay layer containing imported features.
#[derive(Debug, Clone)]
pub struct OverlayLayer {
    pub name: String,
    pub visible: bool,
    pub features: Vec<Feature>,
}

/// Manages imported GIS overlay layers and visibility toggles.
#[derive(Debug, Default, Clone)]
pub struct OverlayStore {
    pub layers: Vec<OverlayLayer>,
}

impl OverlayStore {
    /// Import a `GeoJSON` `FeatureCollection` as a new visible layer.
    pub fn import_geojson(
        &mut self,
        name: impl Into<String>,
        input: &str,
    ) -> Result<usize, String> {
        let features = parse_geojson(input)?;
        let count = features.len();
        self.layers.push(OverlayLayer {
            name: name.into(),
            visible: true,
            features,
        });
        Ok(count)
    }

    /// Import a KML document as a new visible layer.
    pub fn import_kml(&mut self, name: impl Into<String>, input: &str) -> Result<usize, String> {
        let features = parse_kml(input)?;
        let count = features.len();
        self.layers.push(OverlayLayer {
            name: name.into(),
            visible: true,
            features,
        });
        Ok(count)
    }

    /// Import a `.kml`, `.geojson`, or `.json` file from disk.
    pub fn import_file(&mut self, path: &Path) -> Result<usize, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("read failed: {e}"))?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Overlay")
            .to_owned();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("kml"))
        {
            self.import_kml(name, &raw)
        } else {
            self.import_geojson(name, &raw)
        }
    }

    /// Toggle visibility of layer at `index`.
    pub fn toggle(&mut self, index: usize) {
        if let Some(layer) = self.layers.get_mut(index) {
            layer.visible = !layer.visible;
        }
    }

    /// Remove layer at `index`.
    pub fn remove(&mut self, index: usize) {
        if index < self.layers.len() {
            self.layers.remove(index);
        }
    }

    /// Iterate over all features in currently visible layers.
    pub fn visible_features(&self) -> impl Iterator<Item = &Feature> {
        self.layers
            .iter()
            .filter(|layer| layer.visible)
            .flat_map(|layer| layer.features.iter())
    }
}

/// Parse a `GeoJSON` `FeatureCollection` into `otak_cot::Feature`s.
pub fn parse_geojson(input: &str) -> Result<Vec<Feature>, String> {
    let value: Value = serde_json::from_str(input).map_err(|e| format!("invalid JSON: {e}"))?;
    let items = value
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing GeoJSON features array".to_owned())?;
    let mut out = Vec::new();
    for item in items {
        let Some(geom) = item.get("geometry") else {
            continue;
        };
        let Some(gtype) = geom.get("type").and_then(Value::as_str) else {
            continue;
        };
        let Some(coords) = geom.get("coordinates") else {
            continue;
        };
        let uid = item
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .unwrap_or_else(Uuid::new_v4);
        match gtype {
            "Point" => {
                if let Some(v) = parse_geojson_pos(coords) {
                    out.push(Feature::Pin(Pin {
                        uid,
                        lat: v.lat,
                        lon: v.lon,
                    }));
                }
            }
            "LineString" => {
                let pts = parse_geojson_ring(coords);
                if let Some(drawing) = Drawing::new(uid, Kind::Line, pts) {
                    out.push(Feature::Drawing(drawing));
                }
            }
            "Polygon" => {
                if let Some(outer) = coords.as_array().and_then(|rings| rings.first()) {
                    let mut pts = parse_geojson_ring(outer);
                    if pts.len() > 3 && pts.first() == pts.last() {
                        pts.pop();
                    }
                    if let Some(drawing) = Drawing::new(uid, Kind::Polygon, pts) {
                        out.push(Feature::Drawing(drawing));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn parse_geojson_pos(val: &Value) -> Option<Vertex> {
    let arr = val.as_array()?;
    let lon = arr.first()?.as_f64()?;
    let lat = arr.get(1)?.as_f64()?;
    if lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0 {
        Some(Vertex { lat, lon })
    } else {
        None
    }
}

fn parse_geojson_ring(val: &Value) -> Vec<Vertex> {
    val.as_array()
        .map(|arr| arr.iter().filter_map(parse_geojson_pos).collect())
        .unwrap_or_default()
}

/// Export `features` as a `GeoJSON` `FeatureCollection` string.
#[must_use]
pub fn export_geojson(features: &[Feature]) -> String {
    let items: Vec<Value> = features
        .iter()
        .map(|feat| match feat {
            Feature::Pin(pin) => json!({
                "type": "Feature",
                "id": pin.uid.to_string(),
                "properties": { "kind": "Pin" },
                "geometry": { "type": "Point", "coordinates": [pin.lon, pin.lat] }
            }),
            Feature::Drawing(drawing) => {
                let uid = feat.anchor().uid.to_string();
                let ring: Vec<[f64; 2]> =
                    drawing.vertices().iter().map(|v| [v.lon, v.lat]).collect();
                if feat.kind() == Kind::Polygon {
                    let mut closed = ring;
                    if let Some(first) = closed.first().copied()
                        && closed.last().copied() != Some(first)
                    {
                        closed.push(first);
                    }
                    json!({
                        "type": "Feature",
                        "id": uid,
                        "properties": { "kind": "Polygon" },
                        "geometry": { "type": "Polygon", "coordinates": [closed] }
                    })
                } else {
                    json!({
                        "type": "Feature",
                        "id": uid,
                        "properties": { "kind": "Line" },
                        "geometry": { "type": "LineString", "coordinates": ring }
                    })
                }
            }
        })
        .collect();
    serde_json::to_string_pretty(&json!({
        "type": "FeatureCollection",
        "features": items
    }))
    .unwrap_or_else(|_| r#"{"type":"FeatureCollection","features":[]}"#.to_owned())
}

/// Parse KML `<Placemark>` elements (`Point`, `LineString`, `Polygon`) into `otak_cot::Feature`s.
pub fn parse_kml(input: &str) -> Result<Vec<Feature>, String> {
    if !input.contains("<kml") && !input.contains("<Placemark") {
        return Err("input does not look like KML".to_owned());
    }
    let mut out = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find("<Placemark") {
        let after_start = &rest[start..];
        let Some(end) = after_start.find("</Placemark>") else {
            break;
        };
        let block = &after_start[..end];
        let uid = Uuid::new_v4();
        if let Some(coords) = extract_tag(block, "coordinates") {
            let pts = parse_kml_coords(coords);
            if block.contains("<Polygon") {
                let mut ring = pts;
                if ring.len() > 3 && ring.first() == ring.last() {
                    ring.pop();
                }
                if let Some(drawing) = Drawing::new(uid, Kind::Polygon, ring) {
                    out.push(Feature::Drawing(drawing));
                }
            } else if block.contains("<LineString") {
                if let Some(drawing) = Drawing::new(uid, Kind::Line, pts) {
                    out.push(Feature::Drawing(drawing));
                }
            } else if let Some(first) = pts.first() {
                out.push(Feature::Pin(Pin {
                    uid,
                    lat: first.lat,
                    lon: first.lon,
                }));
            }
        }
        rest = &after_start[end + "</Placemark>".len()..];
    }
    Ok(out)
}

fn extract_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    Some(&xml[start..start + end])
}

fn parse_kml_coords(text: &str) -> Vec<Vertex> {
    text.split_whitespace()
        .filter_map(|tuple| {
            let mut parts = tuple.split(',');
            let lon = parts.next()?.parse::<f64>().ok()?;
            let lat = parts.next()?.parse::<f64>().ok()?;
            if lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0 {
                Some(Vertex { lat, lon })
            } else {
                None
            }
        })
        .collect()
}

/// Export `features` as a KML 2.2 document string.
#[must_use]
pub fn export_kml(name: &str, features: &[Feature]) -> String {
    use std::fmt::Write as _;
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<kml xmlns=\"http://www.opengis.net/kml/2.2\">\n  <Document>\n    <name>{name}</name>\n"
    );
    for feat in features {
        let uid = feat.anchor().uid;
        match feat {
            Feature::Pin(pin) => {
                let _ = writeln!(
                    xml,
                    "    <Placemark><name>{uid}</name><Point><coordinates>{},{},0</coordinates></Point></Placemark>",
                    pin.lon, pin.lat
                );
            }
            Feature::Drawing(drawing) => {
                let mut coords = String::new();
                for v in drawing.vertices() {
                    let _ = write!(coords, "{},{},0 ", v.lon, v.lat);
                }
                if feat.kind() == Kind::Polygon {
                    if let Some(first) = drawing.vertices().first() {
                        let _ = write!(coords, "{},{},0", first.lon, first.lat);
                    }
                    let _ = writeln!(
                        xml,
                        "    <Placemark><name>{uid}</name><Polygon><outerBoundaryIs><LinearRing><coordinates>{}</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark>",
                        coords.trim()
                    );
                } else {
                    let _ = writeln!(
                        xml,
                        "    <Placemark><name>{uid}</name><LineString><coordinates>{}</coordinates></LineString></Placemark>",
                        coords.trim()
                    );
                }
            }
        }
    }
    xml.push_str("  </Document>\n</kml>\n");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_features() -> Vec<Feature> {
        vec![
            Feature::Pin(Pin {
                uid: Uuid::new_v4(),
                lat: 38.8977,
                lon: -77.0365,
            }),
            Feature::Drawing(
                Drawing::new(
                    Uuid::new_v4(),
                    Kind::Line,
                    vec![
                        Vertex {
                            lat: 38.89,
                            lon: -77.04,
                        },
                        Vertex {
                            lat: 38.90,
                            lon: -77.03,
                        },
                    ],
                )
                .unwrap(),
            ),
            Feature::Drawing(
                Drawing::new(
                    Uuid::new_v4(),
                    Kind::Polygon,
                    vec![
                        Vertex {
                            lat: 38.89,
                            lon: -77.04,
                        },
                        Vertex {
                            lat: 38.90,
                            lon: -77.04,
                        },
                        Vertex {
                            lat: 38.90,
                            lon: -77.03,
                        },
                    ],
                )
                .unwrap(),
            ),
        ]
    }

    #[test]
    fn geojson_export_and_import_round_trips_all_geometry_types() {
        let features = sample_features();
        let json = export_geojson(&features);
        let parsed = parse_geojson(&json).expect("valid geojson");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].kind(), Kind::Pin);
        assert_eq!(parsed[1].kind(), Kind::Line);
        assert_eq!(parsed[2].kind(), Kind::Polygon);
    }

    #[test]
    fn kml_export_and_import_round_trips_and_store_toggles_visibility() {
        let features = sample_features();
        let kml = export_kml("Mission Overlay", &features);
        let mut store = OverlayStore::default();
        let count = store.import_kml("Mission", &kml).expect("valid kml");
        assert_eq!(count, 3);
        assert_eq!(store.visible_features().count(), 3);
        store.toggle(0);
        assert_eq!(store.visible_features().count(), 0);
        store.remove(0);
        assert!(store.layers.is_empty());
    }
}
