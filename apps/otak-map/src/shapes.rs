//! Expanded tactical drawing shapes (circles, rectangles, ellipses) and ATAK-compatible styling.

use otak_cot::{Element, Vertex};
use std::f64::consts::TAU;

const EARTH_RADIUS_M: f64 = 6_378_137.0;
const MAX_LAT: f64 = 85.051_128_779_806_6;

/// Stroke and fill styling for tactical drawings, serializable to ATAK signed-ARGB `CoT` attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawStyle {
    pub name: &'static str,
    pub stroke_rgb: [u8; 3],
    pub fill_alpha: u8,
    pub stroke_width: f32,
}

impl Default for DrawStyle {
    fn default() -> Self {
        Self::PALETTE[0].clone()
    }
}

impl DrawStyle {
    /// Preset tactical style palette.
    pub const PALETTE: [Self; 5] = [
        Self {
            name: "Blue",
            stroke_rgb: [0x3b, 0xa3, 0xff],
            fill_alpha: 0x40,
            stroke_width: 2.5,
        },
        Self {
            name: "Red",
            stroke_rgb: [0xe0, 0x48, 0x48],
            fill_alpha: 0x40,
            stroke_width: 2.5,
        },
        Self {
            name: "Yellow",
            stroke_rgb: [0xf5, 0xc8, 0x42],
            fill_alpha: 0x40,
            stroke_width: 2.5,
        },
        Self {
            name: "Green",
            stroke_rgb: [0x52, 0xd1, 0x7c],
            fill_alpha: 0x40,
            stroke_width: 2.5,
        },
        Self {
            name: "White",
            stroke_rgb: [0xf0, 0xf4, 0xf8],
            fill_alpha: 0x33,
            stroke_width: 2.5,
        },
    ];

    /// Signed 32-bit ARGB integer used by ATAK `<strokeColor>` / `<fillColor>`.
    #[must_use]
    pub const fn argb_i32(alpha: u8, rgb: [u8; 3]) -> i32 {
        let u = ((alpha as u32) << 24)
            | ((rgb[0] as u32) << 16)
            | ((rgb[1] as u32) << 8)
            | (rgb[2] as u32);
        i32::from_ne_bytes(u.to_ne_bytes())
    }

    /// Build ATAK-compatible `<strokeColor>`, `<strokeWeight>`, and `<fillColor>` `CoT` detail elements.
    #[must_use]
    pub fn to_cot_elements(&self) -> Vec<Element> {
        vec![
            Element {
                name: "strokeColor".into(),
                attrs: vec![(
                    "value".into(),
                    Self::argb_i32(0xFF, self.stroke_rgb).to_string(),
                )],
                inner_xml: String::new(),
            },
            Element {
                name: "strokeWeight".into(),
                attrs: vec![("value".into(), format!("{:.1}", self.stroke_width))],
                inner_xml: String::new(),
            },
            Element {
                name: "fillColor".into(),
                attrs: vec![(
                    "value".into(),
                    Self::argb_i32(self.fill_alpha, self.stroke_rgb).to_string(),
                )],
                inner_xml: String::new(),
            },
        ]
    }
}

/// Generate a closed ring of `segments` vertices approximating a geodesic circle / range ring.
#[must_use]
pub fn circle_polygon(center: Vertex, radius_meters: f64, segments: usize) -> Vec<Vertex> {
    let n = segments.clamp(8, 64);
    let r = radius_meters.max(1.0);
    let lat_rad = center.lat.to_radians();
    let dlat_deg = (r / EARTH_RADIUS_M).to_degrees();
    let dlon_deg = (r / (EARTH_RADIUS_M * lat_rad.cos().max(0.01))).to_degrees();
    (0..n)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let theta = TAU * (i as f64) / (n as f64);
            Vertex {
                lat: (center.lat + dlat_deg * theta.sin()).clamp(-MAX_LAT, MAX_LAT),
                lon: ((center.lon + dlon_deg * theta.cos() + 180.0).rem_euclid(360.0)) - 180.0,
            }
        })
        .collect()
}

/// Generate a 4-vertex axis-aligned rectangle polygon from two opposite corners.
#[must_use]
pub fn rectangle_polygon(a: Vertex, b: Vertex) -> Vec<Vertex> {
    let min_lat = a.lat.min(b.lat).clamp(-MAX_LAT, MAX_LAT);
    let max_lat = a.lat.max(b.lat).clamp(-MAX_LAT, MAX_LAT);
    let min_lon = a.lon.min(b.lon);
    let max_lon = a.lon.max(b.lon);
    vec![
        Vertex {
            lat: max_lat,
            lon: min_lon,
        },
        Vertex {
            lat: max_lat,
            lon: max_lon,
        },
        Vertex {
            lat: min_lat,
            lon: max_lon,
        },
        Vertex {
            lat: min_lat,
            lon: min_lon,
        },
    ]
}

/// Generate an oriented ellipse polygon with `semi_major_m` and `semi_minor_m` radii.
#[must_use]
pub fn ellipse_polygon(
    center: Vertex,
    semi_major_m: f64,
    semi_minor_m: f64,
    bearing_deg: f64,
    segments: usize,
) -> Vec<Vertex> {
    let count = segments.clamp(8, 64);
    let major = semi_major_m.max(1.0);
    let minor = semi_minor_m.max(1.0);
    let rot = bearing_deg.to_radians();
    let cos_r = rot.cos();
    let sin_r = rot.sin();
    let cos_lat = center.lat.to_radians().cos().max(0.01);
    (0..count)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let theta = TAU * (i as f64) / (count as f64);
            let local_x = major * theta.cos();
            let local_y = minor * theta.sin();
            let east_m = local_x * cos_r - local_y * sin_r;
            let north_m = local_x * sin_r + local_y * cos_r;
            let lat =
                (center.lat + (north_m / EARTH_RADIUS_M).to_degrees()).clamp(-MAX_LAT, MAX_LAT);
            let lon = ((center.lon + (east_m / (EARTH_RADIUS_M * cos_lat)).to_degrees() + 180.0)
                .rem_euclid(360.0))
                - 180.0;
            Vertex { lat, lon }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use otak_cot::{Drawing, Kind};
    use uuid::Uuid;

    #[test]
    fn circle_rectangle_and_ellipse_produce_valid_cot_polygons() {
        let center = Vertex {
            lat: 38.8977,
            lon: -77.0365,
        };
        let circle = circle_polygon(center, 500.0, 24);
        assert_eq!(circle.len(), 24);
        assert!(Drawing::new(Uuid::new_v4(), Kind::Polygon, circle).is_some());

        let rect = rectangle_polygon(
            Vertex {
                lat: 38.89,
                lon: -77.05,
            },
            Vertex {
                lat: 38.91,
                lon: -77.02,
            },
        );
        assert_eq!(rect.len(), 4);
        assert!(Drawing::new(Uuid::new_v4(), Kind::Polygon, rect).is_some());

        let ellipse = ellipse_polygon(center, 1000.0, 400.0, 45.0, 24);
        assert_eq!(ellipse.len(), 24);
        assert!(Drawing::new(Uuid::new_v4(), Kind::Polygon, ellipse).is_some());
    }

    #[test]
    fn draw_style_emits_atak_argb_elements() {
        let style = &DrawStyle::PALETTE[1]; // Red
        let elements = style.to_cot_elements();
        assert_eq!(elements.len(), 3);
        assert_eq!(elements[0].name, "strokeColor");
        assert_eq!(elements[1].name, "strokeWeight");
        assert_eq!(elements[2].name, "fillColor");
    }
}
