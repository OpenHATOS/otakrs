use crate::Pin;
use jiff::Timestamp;
use std::fmt::Write;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub lat: f64,
    pub lon: f64,
}

impl Vertex {
    fn parse(value: &str) -> Option<Self> {
        let (lat, lon) = value.split_once(',')?;
        Some(Self {
            lat: lat.parse().ok()?,
            lon: lon.parse().ok()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pin,
    Line,
    Polygon,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    uid: Uuid,
    kind: Kind,
    vertices: Vec<Vertex>,
}

impl Drawing {
    // Leave room for the event envelope and closing link in the 8 KiB profile.
    pub const MAX_VERTICES: usize = 96;

    #[must_use]
    pub fn valid(kind: Kind, vertices: &[Vertex]) -> bool {
        if !(2..=Self::MAX_VERTICES).contains(&vertices.len())
            || vertices
                .iter()
                .any(|v| !(v.lat.abs() <= Pin::MAX_LAT && v.lon.abs() <= 180.))
            || vertices.windows(2).any(|pair| pair[0] == pair[1])
            || vertices.first() == vertices.last()
        {
            return false;
        }
        match kind {
            Kind::Pin => false,
            Kind::Line => true,
            Kind::Polygon => {
                let a = vertices[0];
                let dx = |v: Vertex| (v.lon - a.lon + 180.).rem_euclid(360.) - 180.;
                let twice_area: f64 = vertices[1..]
                    .windows(2)
                    .map(|pair| {
                        dx(pair[0]) * (pair[1].lat - a.lat) - dx(pair[1]) * (pair[0].lat - a.lat)
                    })
                    .sum();
                twice_area.abs() > f64::EPSILON
            }
        }
    }

    #[must_use]
    pub fn new(uid: Uuid, kind: Kind, vertices: Vec<Vertex>) -> Option<Self> {
        Self::valid(kind, &vertices).then_some(Self {
            uid,
            kind,
            vertices,
        })
    }

    #[must_use]
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }
}

/// Events accepted by the shared map, with vertices in drawing order.
#[derive(Clone, Debug, PartialEq)]
pub enum Feature {
    Pin(Pin),
    Drawing(Drawing),
}

impl Feature {
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self {
            Self::Pin(_) => Kind::Pin,
            Self::Drawing(d) => d.kind,
        }
    }

    #[must_use]
    pub fn anchor(&self) -> Pin {
        match self {
            Self::Pin(p) => *p,
            Self::Drawing(d) => Pin {
                uid: d.uid,
                lat: d.vertices[0].lat,
                lon: d.vertices[0].lon,
            },
        }
    }

    #[must_use]
    pub fn from_xml(xml: &str) -> Option<Self> {
        if xml.len() > Pin::MAX_BYTES {
            return None;
        }
        let doc = roxmltree::Document::parse(xml).ok()?;
        let event = doc.root_element();
        let point = Pin::parse_point(event)?;
        match event.attribute("type")? {
            "b-m-p-s-p-i" => return Some(Self::Pin(point)),
            "u-d-f" => (),
            _ => return None,
        }
        let mut details = event.children().filter(|node| node.has_tag_name("detail"));
        let detail = details.next()?;
        if details.next().is_some() {
            return None;
        }
        let mut vertices = Vec::new();
        for link in detail.children().filter(|node| node.has_tag_name("link")) {
            if vertices.len() > Drawing::MAX_VERTICES {
                return None;
            }
            vertices.push(Vertex::parse(link.attribute("point")?)?);
        }
        let kind = if vertices.len() > 1 && vertices.first() == vertices.last() {
            vertices.pop();
            Kind::Polygon
        } else {
            Kind::Line
        };
        Drawing::new(point.uid, kind, vertices).map(Self::Drawing)
    }

    #[must_use]
    pub fn to_xml(&self, now: Timestamp) -> String {
        let drawing = match self {
            Self::Pin(p) => return p.to_xml(now),
            Self::Drawing(d) => d,
        };
        let mut xml = self.anchor().start_xml(now, "u-d-f");
        let vertices = drawing.vertices();
        let closing = (drawing.kind == Kind::Polygon).then_some(&vertices[0]);
        for v in vertices.iter().chain(closing) {
            let _ = write!(xml, r#"<link point="{:?},{:?}"/>"#, v.lat, v.lon);
        }
        xml.push_str("</detail></event>");
        xml
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic geometry following ATAK-CIV DrawingShape and EditablePolyline.toCot.
    const A: Vertex = Vertex { lat: 1., lon: 179. };
    const B: Vertex = Vertex {
        lat: 1.,
        lon: -179.,
    };
    const C: Vertex = Vertex {
        lat: 2.,
        lon: -179.,
    };

    #[test]
    fn closed_link_distinguishes_polygon_from_line() {
        for kind in [Kind::Line, Kind::Polygon] {
            let feature = Feature::Drawing(Drawing::new(Uuid::nil(), kind, vec![A, B, C]).unwrap());
            let xml = feature.to_xml(Timestamp::UNIX_EPOCH);
            assert!(xml.contains(r#"type="u-d-f""#));
            assert_eq!(
                xml.matches(r#"<link point="1.0,179.0"/>"#).count(),
                if kind == Kind::Polygon { 2 } else { 1 }
            );
            assert_eq!(Feature::from_xml(&xml), Some(feature));
            assert_eq!(Feature::from_xml(&xml.replace("-179.0", "NaN")), None);
        }
    }

    #[test]
    fn reject_incomplete_or_degenerate_drawings() {
        assert!(!Drawing::valid(Kind::Line, &[A]));
        assert!(!Drawing::valid(Kind::Line, &[A, A]));
        assert!(!Drawing::valid(Kind::Polygon, &[A, B]));
        assert!(!Drawing::valid(
            Kind::Polygon,
            &[A, B, Vertex { lat: 1., lon: 178. }]
        ));
        assert!(!Drawing::valid(Kind::Line, &[A, B, C, A]));
    }
}
