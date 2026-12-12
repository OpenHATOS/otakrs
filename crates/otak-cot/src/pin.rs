use jiff::{Timestamp, civil::DateTime};
use uuid::Uuid;

/// Geographic fields of an archived `CoT` spot map point. Keep the original XML for relay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub uid: Uuid,
    pub lat: f64,
    pub lon: f64,
}

impl Pin {
    pub const MAX_LAT: f64 = 85.051_128_779_806_6;
    pub const MAX_BYTES: usize = 8192;

    /// Read the shared map profile, not arbitrary `CoT` event types.
    #[must_use]
    pub fn from_xml(xml: &str) -> Option<Self> {
        if xml.len() > Self::MAX_BYTES {
            return None;
        }
        let doc = roxmltree::Document::parse(xml).ok()?;
        let event = doc.root_element();
        if event.attribute("type")? != "b-m-p-s-p-i" {
            return None;
        }
        Self::parse_point(event)
    }

    pub(crate) fn parse_point(event: roxmltree::Node<'_, '_>) -> Option<Self> {
        if !event.has_tag_name("event")
            || event.attribute("version")? != "2.0"
            || event.attribute("how")? != "h-e"
        {
            return None;
        }
        for key in ["time", "start", "stale"] {
            let stamp = event.attribute(key)?;
            let utc = stamp
                .strip_suffix('Z')
                .or_else(|| stamp.strip_suffix("+00:00"))?;
            utc.parse::<DateTime>().ok()?;
        }
        let mut points = event.children().filter(|node| node.has_tag_name("point"));
        let point = points.next()?;
        if points.next().is_some() {
            return None;
        }
        let pin = Self {
            uid: event.attribute("uid")?.parse().ok()?,
            lat: point.attribute("lat")?.parse().ok()?,
            lon: point.attribute("lon")?.parse().ok()?,
        };
        (pin.lat.abs() <= Self::MAX_LAT && pin.lon.abs() <= 180.0).then_some(pin)
    }

    /// Emit a human-entered spot point with unknown elevation and errors.
    #[must_use]
    pub fn to_xml(self, now: Timestamp) -> String {
        let mut xml = self.start_xml(now, "b-m-p-s-p-i");
        xml.push_str("</detail></event>");
        xml
    }

    pub(crate) fn start_xml(self, now: Timestamp, kind: &str) -> String {
        format!(
            concat!(
                r#"<event version="2.0" uid="{}" type="{}" time="{:.3}" start="{:.3}" "#,
                r#"stale="9999-12-31T23:59:59.999Z" how="h-e" access="Undefined">"#,
                r#"<point lat="{}" lon="{}" hae="9999999" ce="9999999" le="9999999"/>"#,
                "<detail><archive/>"
            ),
            self.uid, kind, now, now, self.lat, self.lon
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic spot point, based on the wiki CoT XML standard.
    #[test]
    fn spot_point_wire_format() {
        let pin = Pin {
            uid: Uuid::from_u128(1),
            lat: -34.001_234,
            lon: 179.99,
        };
        let xml = pin.to_xml(Timestamp::UNIX_EPOCH);
        assert!(xml.contains(r#"time="1970-01-01T00:00:00.000Z""#));
        assert!(xml.contains(
            r#"<point lat="-34.001234" lon="179.99" hae="9999999" ce="9999999" le="9999999"/>"#
        ));
        assert_eq!(Pin::from_xml(&xml), Some(pin));
        assert_eq!(Pin::from_xml(&xml.replace(".000Z", "+00:00")), Some(pin));
        for invalid in [
            xml.replace("179.99", "181"),
            xml.replace("-34.001234", "NaN"),
            xml.replace("b-m-p-s-p-i", "b-t-f"),
            xml.replace("1970-", "invalid-"),
        ] {
            assert_eq!(Pin::from_xml(&invalid), None);
        }
    }
}
