//! `Event` ↔ `TakMessage` conversion with lossless detail promotion.

use crate::v1::{
    Contact, CotEvent, Detail as ProtoDetail, Group, PrecisionLocation, Status, TakMessage, Takv,
    Track,
};
use otak_cot::{CotError, CotTime, Detail, Element, Event, Point};
use std::collections::HashMap;
use std::fmt;

/// A value that cannot be represented in the other codec.
#[derive(Debug)]
pub enum ConvertError {
    Time(&'static str),
    Xml(CotError),
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Time(field) => write!(f, "{field} is outside the representable range"),
            Self::Xml(err) => write!(f, "invalid xmlDetail: {err}"),
        }
    }
}

impl std::error::Error for ConvertError {}

#[derive(Default)]
struct Typed {
    contact: Option<Contact>,
    group: Option<Group>,
    precision_location: Option<PrecisionLocation>,
    status: Option<Status>,
    takv: Option<Takv>,
    track: Option<Track>,
}

fn count_names(elements: &[Element]) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for element in elements {
        *counts.entry(element.name.as_str()).or_insert(0) += 1;
    }
    counts
}

fn attrs_allowed(element: &Element, allowed: &[&str]) -> bool {
    element.inner_xml.is_empty()
        && element
            .attrs
            .iter()
            .all(|(name, value)| allowed.contains(&name.as_str()) && !value.is_empty())
}

fn attr<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    element
        .attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// RFC-0002: promote only unique, losslessly representable elements.
fn promote(element: &Element) -> Option<Typed> {
    let mut typed = Typed::default();
    match element.name.as_str() {
        "contact" if attrs_allowed(element, &["endpoint", "callsign"]) => {
            typed.contact = Some(Contact {
                endpoint: attr(element, "endpoint").unwrap_or_default().to_owned(),
                callsign: attr(element, "callsign").unwrap_or_default().to_owned(),
            });
        }
        "__group" if attrs_allowed(element, &["name", "role"]) => {
            typed.group = Some(Group {
                name: attr(element, "name").unwrap_or_default().to_owned(),
                role: attr(element, "role").unwrap_or_default().to_owned(),
            });
        }
        "precisionlocation" if attrs_allowed(element, &["geopointsrc", "altsrc"]) => {
            typed.precision_location = Some(PrecisionLocation {
                geopointsrc: attr(element, "geopointsrc").unwrap_or_default().to_owned(),
                altsrc: attr(element, "altsrc").unwrap_or_default().to_owned(),
            });
        }
        "status" => {
            let battery = attr(element, "battery")?;
            if element.inner_xml.is_empty()
                && element.attrs.len() == 1
                && battery
                    .parse::<u32>()
                    .is_ok_and(|value| value.to_string() == battery)
            {
                typed.status = Some(Status {
                    battery: battery.parse().ok()?,
                });
            }
        }
        "takv" if attrs_allowed(element, &["device", "platform", "os", "version"]) => {
            typed.takv = Some(Takv {
                device: attr(element, "device").unwrap_or_default().to_owned(),
                platform: attr(element, "platform").unwrap_or_default().to_owned(),
                os: attr(element, "os").unwrap_or_default().to_owned(),
                version: attr(element, "version").unwrap_or_default().to_owned(),
            });
        }
        "track" => {
            let speed = attr(element, "speed")?;
            let course = attr(element, "course")?;
            if element.inner_xml.is_empty()
                && element.attrs.len() == 2
                && stable_f64(speed)
                && stable_f64(course)
            {
                typed.track = Some(Track {
                    speed: speed.parse().ok()?,
                    course: course.parse().ok()?,
                });
            }
        }
        _ => {}
    }
    let used = typed.contact.is_some()
        || typed.group.is_some()
        || typed.precision_location.is_some()
        || typed.status.is_some()
        || typed.takv.is_some()
        || typed.track.is_some();
    used.then_some(typed)
}

fn stable_f64(value: &str) -> bool {
    value
        .parse::<f64>()
        .is_ok_and(|parsed| parsed.is_finite() && parsed.to_string() == value)
}

/// Merge promoted typed fields into one `Detail`.
fn merge(target: &mut Typed, source: Typed) {
    target.contact = target.contact.take().or(source.contact);
    target.group = target.group.take().or(source.group);
    target.precision_location = target
        .precision_location
        .take()
        .or(source.precision_location);
    target.status = target.status.take().or(source.status);
    target.takv = target.takv.take().or(source.takv);
    target.track = target.track.take().or(source.track);
}

fn ms(time: CotTime, field: &'static str) -> Result<u64, ConvertError> {
    u64::try_from(time).map_err(|_| ConvertError::Time(field))
}

fn cot_time(ms: u64, field: &'static str) -> Result<CotTime, ConvertError> {
    CotTime::try_from(ms).map_err(|_| ConvertError::Time(field))
}

/// Convert an event to a TAK Protocol v1 message.
///
/// # Errors
/// Pre-epoch times have no unsigned representation.
pub fn to_tak_message(event: &Event) -> Result<TakMessage, ConvertError> {
    let counts = count_names(&event.detail.elements);
    let mut xml = String::new();
    let mut typed = Typed::default();
    for element in &event.detail.elements {
        if counts.get(element.name.as_str()) == Some(&1) {
            if let Some(value) = promote(element) {
                merge(&mut typed, value);
                continue;
            }
        }
        xml.push_str(&element.to_xml());
    }
    let access = event
        .access
        .as_deref()
        .filter(|value| !value.is_empty() && *value != "Undefined")
        .unwrap_or_default()
        .to_owned();
    Ok(TakMessage {
        tak_control: None,
        submission_time: 0,
        creation_time: 0,
        cot_event: Some(CotEvent {
            r#type: event.cot_type.clone(),
            access,
            qos: event.qos.clone().unwrap_or_default(),
            opex: event.opex.clone().unwrap_or_default(),
            uid: event.uid.clone(),
            send_time: ms(event.time, "time")?,
            start_time: ms(event.start, "start")?,
            stale_time: ms(event.stale, "stale")?,
            how: event.how.clone(),
            lat: event.point.lat,
            lon: event.point.lon,
            hae: event.point.hae,
            ce: event.point.ce,
            le: event.point.le,
            detail: Some(ProtoDetail {
                xml_detail: xml,
                contact: typed.contact,
                group: typed.group,
                precision_location: typed.precision_location,
                status: typed.status,
                takv: typed.takv,
                track: typed.track,
            }),
            caveat: event.caveat.clone().unwrap_or_default(),
            releaseable_to: event.releaseable_to.clone().unwrap_or_default(),
        }),
    })
}

fn text(pair: (&str, &str)) -> Option<(String, String)> {
    (!pair.1.is_empty()).then(|| (pair.0.to_owned(), pair.1.to_owned()))
}

fn typed_elements(detail: &ProtoDetail) -> Vec<Element> {
    let mut elements = Vec::new();
    let mut push = |name: &str, attrs: Vec<(String, String)>| {
        elements.push(Element {
            name: name.to_owned(),
            attrs,
            inner_xml: String::new(),
        });
    };
    if let Some(contact) = &detail.contact {
        let attrs = [
            text(("endpoint", contact.endpoint.as_str())),
            text(("callsign", contact.callsign.as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        push("contact", attrs);
    }
    if let Some(group) = &detail.group {
        let attrs = [
            text(("name", group.name.as_str())),
            text(("role", group.role.as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        push("__group", attrs);
    }
    if let Some(location) = &detail.precision_location {
        let attrs = [
            text(("geopointsrc", location.geopointsrc.as_str())),
            text(("altsrc", location.altsrc.as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        push("precisionlocation", attrs);
    }
    if let Some(status) = &detail.status {
        push(
            "status",
            vec![("battery".to_owned(), status.battery.to_string())],
        );
    }
    if let Some(takv) = &detail.takv {
        let attrs = [
            text(("device", takv.device.as_str())),
            text(("platform", takv.platform.as_str())),
            text(("os", takv.os.as_str())),
            text(("version", takv.version.as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        push("takv", attrs);
    }
    if let Some(track) = &detail.track {
        let attrs = [
            text(("speed", track.speed.to_string().as_str())),
            text(("course", track.course.to_string().as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        push("track", attrs);
    }
    elements
}

/// Convert a TAK Protocol v1 message to an event.
///
/// # Errors
/// Returns an error for out-of-range times or malformed `xmlDetail`.
pub fn from_tak_message(message: &TakMessage) -> Result<Event, ConvertError> {
    let event = message
        .cot_event
        .as_ref()
        .ok_or(ConvertError::Xml(CotError::MissingAttr("cotEvent")))?;
    let proto_detail = event.detail.clone().unwrap_or_default();
    let xml_detail = if proto_detail.xml_detail.is_empty() {
        Detail::default()
    } else {
        Detail::from_inner_xml(&proto_detail.xml_detail).map_err(ConvertError::Xml)?
    };
    let xml_names: Vec<&str> = xml_detail
        .elements
        .iter()
        .map(|element| element.name.as_str())
        .collect();
    let mut elements: Vec<Element> = typed_elements(&proto_detail)
        .into_iter()
        .filter(|element| !xml_names.contains(&element.name.as_str()))
        .collect();
    elements.extend(xml_detail.elements);
    Ok(Event {
        version: "2.0".into(),
        uid: event.uid.clone(),
        cot_type: event.r#type.clone(),
        how: event.how.clone(),
        time: cot_time(event.send_time, "sendTime")?,
        start: cot_time(event.start_time, "startTime")?,
        stale: cot_time(event.stale_time, "staleTime")?,
        access: (!event.access.is_empty()).then(|| event.access.clone()),
        qos: (!event.qos.is_empty()).then(|| event.qos.clone()),
        opex: (!event.opex.is_empty()).then(|| event.opex.clone()),
        caveat: (!event.caveat.is_empty()).then(|| event.caveat.clone()),
        releaseable_to: (!event.releaseable_to.is_empty()).then(|| event.releaseable_to.clone()),
        point: Point {
            lat: event.lat,
            lon: event.lon,
            hae: event.hae,
            ce: event.ce,
            le: event.le,
        },
        detail: Detail { elements },
    })
}
