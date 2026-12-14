use clap::ValueEnum;
use otak_cot::Event;
use serde::Serialize;

/// Event rendering format for CLI output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum OutputFormat {
    /// Raw `CoT` XML document.
    #[default]
    Xml,
    /// Single-line JSON object.
    Json,
    /// Compact human-readable summary line.
    Line,
}

#[derive(Serialize)]
struct JsonPoint {
    lat: f64,
    lon: f64,
    hae: f64,
    ce: f64,
    le: f64,
}

#[derive(Serialize)]
struct JsonEvent<'a> {
    uid: &'a str,
    #[serde(rename = "type")]
    cot_type: &'a str,
    how: &'a str,
    time: String,
    start: String,
    stale: String,
    point: JsonPoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    callsign: Option<&'a str>,
}

fn callsign(event: &Event) -> Option<&str> {
    let contact = event
        .detail
        .elements
        .iter()
        .find(|child| child.name == "contact")?;
    contact
        .attrs
        .iter()
        .find(|(key, _)| key == "callsign")
        .map(|(_, value)| value.as_str())
        .filter(|value| !value.is_empty())
}

/// Render one `CoT` event according to `format`.
#[must_use]
pub fn format_event(event: &Event, format: OutputFormat) -> String {
    match format {
        OutputFormat::Xml => event.to_xml(),
        OutputFormat::Json => {
            let view = JsonEvent {
                uid: &event.uid,
                cot_type: &event.cot_type,
                how: &event.how,
                time: event.time.to_string(),
                start: event.start.to_string(),
                stale: event.stale.to_string(),
                point: JsonPoint {
                    lat: event.point.lat,
                    lon: event.point.lon,
                    hae: event.point.hae,
                    ce: event.point.ce,
                    le: event.point.le,
                },
                callsign: callsign(event),
            };
            serde_json::to_string(&view).unwrap_or_else(|_| event.to_xml())
        }
        OutputFormat::Line => {
            let time = event.time.to_string();
            let base = format!(
                "{time} {} {} ({:.5}, {:.5})",
                event.cot_type, event.uid, event.point.lat, event.point.lon
            );
            match callsign(event) {
                Some(name) => format!("{base} [{name}]"),
                None => base,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sa() -> Event {
        let xml = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/cot/atak_sa.xml"
        ))
        .unwrap();
        Event::from_xml(&xml).unwrap()
    }

    #[test]
    fn formats_xml_json_and_line() {
        let event = sa();
        let xml = format_event(&event, OutputFormat::Xml);
        assert!(xml.starts_with("<event "));

        let json = format_event(&event, OutputFormat::Json);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["uid"], "ANDROID-35482910482910");
        assert_eq!(parsed["type"], "a-f-G-U-C");
        assert!(parsed["point"]["lat"].is_f64());

        let line = format_event(&event, OutputFormat::Line);
        assert!(line.contains("ANDROID-35482910482910"), "{line}");
        assert!(line.contains("a-f-G-U-C"), "{line}");
    }
}
