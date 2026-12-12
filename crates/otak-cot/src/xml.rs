use crate::CotTime;
use crate::error::CotError;
use crate::event::{Detail, Element, Event, Point, UNKNOWN};
use quick_xml::events::{BytesStart, Event as XmlEvent};
use quick_xml::reader::Reader;
use std::str::FromStr;

pub const MAX_EVENT_LEN: usize = 8 * 1024 * 1024;

impl FromStr for Event {
    type Err = CotError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::from_xml(input)
    }
}

impl Event {
    /// Parse one `CoT` event. Detail children are retained verbatim.
    ///
    /// # Errors
    /// Returns [`CotError`] for oversized, malformed, or incomplete input.
    pub fn from_xml(input: &str) -> Result<Self, CotError> {
        if input.len() > MAX_EVENT_LEN {
            return Err(CotError::TooLarge);
        }
        let input = input.trim_start_matches('\u{feff}').trim();
        let mut reader = Reader::from_str(input);
        let mut buf = Vec::new();
        loop {
            match reader
                .read_event_into(&mut buf)
                .map_err(|err| xml_error(&err))?
            {
                XmlEvent::Start(start) if start.local_name().as_ref() == b"event" => {
                    return parse_event(&mut reader, &start, input);
                }
                XmlEvent::Eof => return Err(CotError::MissingAttr("event")),
                _ => {}
            }
        }
    }

    /// Serialize without an XML declaration. Detail content is written verbatim.
    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut out = String::with_capacity(256 + self.detail.elements.len() * 64);
        out.push_str("<event");
        for (name, value) in [
            ("version", Some(self.version.as_str())),
            ("uid", Some(self.uid.as_str())),
            ("type", Some(self.cot_type.as_str())),
            ("time", None),
            ("start", None),
            ("stale", None),
            ("how", Some(self.how.as_str())),
            ("access", self.access.as_deref()),
            ("qos", self.qos.as_deref()),
            ("opex", self.opex.as_deref()),
            ("caveat", self.caveat.as_deref()),
            ("releaseableTo", self.releaseable_to.as_deref()),
        ] {
            match (name, value) {
                ("time" | "start" | "stale", _) => {
                    let stamp = match name {
                        "time" => self.time,
                        "start" => self.start,
                        _ => self.stale,
                    };
                    push_attr(&mut out, name, &stamp.to_string());
                }
                (name, Some(value)) => push_attr(&mut out, name, value),
                _ => {}
            }
        }
        out.push('>');
        out.push_str("<point");
        for (name, value) in [
            ("lat", self.point.lat),
            ("lon", self.point.lon),
            ("hae", self.point.hae),
            ("ce", self.point.ce),
            ("le", self.point.le),
        ] {
            push_attr(&mut out, name, &value.to_string());
        }
        out.push_str("/><detail>");
        for element in &self.detail.elements {
            out.push_str(&element.to_xml());
        }
        out.push_str("</detail></event>");
        out
    }
}

fn parse_event(
    reader: &mut Reader<&[u8]>,
    start: &BytesStart<'_>,
    input: &str,
) -> Result<Event, CotError> {
    let attr = |name: &'static str| -> Result<String, CotError> {
        attribute(start, name)?.ok_or(CotError::MissingAttr(name))
    };
    let version = attr("version")?;
    let uid = attr("uid")?;
    let cot_type = attr("type")?;
    let how = attr("how")?;
    let time = parse_time(&attr("time")?)?;
    let start_time = parse_time(&attr("start")?)?;
    let stale = parse_time(&attr("stale")?)?;
    let opt = |name: &str| -> Result<Option<String>, CotError> { attribute(start, name) };

    let mut point = None;
    let mut detail = Detail::default();
    let mut buf = Vec::new();
    loop {
        match reader
            .read_event_into(&mut buf)
            .map_err(|err| xml_error(&err))?
        {
            XmlEvent::Start(element) | XmlEvent::Empty(element)
                if element.local_name().as_ref() == b"point" =>
            {
                point = Some(parse_point(&element)?);
            }
            XmlEvent::Start(element) if element.local_name().as_ref() == b"detail" => {
                detail = parse_detail(reader, input)?;
            }
            XmlEvent::End(element) if element.local_name().as_ref() == b"event" => break,
            XmlEvent::Eof => return Err(CotError::Xml("unclosed <event>".into())),
            _ => {}
        }
    }
    Ok(Event {
        version,
        uid,
        cot_type,
        how,
        time,
        start: start_time,
        stale,
        access: opt("access")?,
        qos: opt("qos")?,
        opex: opt("opex")?,
        caveat: opt("caveat")?,
        releaseable_to: opt("releaseableTo")?,
        point: point.ok_or(CotError::MissingAttr("point"))?,
        detail,
    })
}

fn parse_point(element: &BytesStart<'_>) -> Result<Point, CotError> {
    let number = |name: &'static str| -> Result<Option<f64>, CotError> {
        match attribute(element, name)? {
            Some(value) => value
                .parse()
                .map(Some)
                .map_err(|_| CotError::BadNumber { attr: name, value }),
            None => Ok(None),
        }
    };
    Ok(Point {
        lat: number("lat")?.ok_or(CotError::MissingAttr("lat"))?,
        lon: number("lon")?.ok_or(CotError::MissingAttr("lon"))?,
        hae: number("hae")?.unwrap_or(UNKNOWN),
        ce: number("ce")?.unwrap_or(UNKNOWN),
        le: number("le")?.unwrap_or(UNKNOWN),
    })
}

impl Detail {
    /// Parse the children of `<detail>`, as carried by protobuf `xmlDetail`.
    ///
    /// # Errors
    /// Returns [`CotError`] for malformed or oversized input.
    pub fn from_inner_xml(inner: &str) -> Result<Self, CotError> {
        if inner.len() > MAX_EVENT_LEN {
            return Err(CotError::TooLarge);
        }
        let wrapped = format!("<detail>{inner}</detail>");
        let mut reader = Reader::from_str(&wrapped);
        match reader
            .read_event_into(&mut Vec::new())
            .map_err(|err| xml_error(&err))?
        {
            XmlEvent::Start(element) if element.local_name().as_ref() == b"detail" => {
                parse_detail(&mut reader, &wrapped)
            }
            _ => Err(CotError::Xml(
                "xmlDetail does not start with <detail>".into(),
            )),
        }
    }
}

fn parse_detail(reader: &mut Reader<&[u8]>, source: &str) -> Result<Detail, CotError> {
    let mut elements = Vec::new();
    let mut buf = Vec::new();
    loop {
        match reader
            .read_event_into(&mut buf)
            .map_err(|err| xml_error(&err))?
        {
            XmlEvent::Start(element) => {
                let name = decode_name(&element)?;
                let attrs = attributes(&element)?;
                let span = reader
                    .read_to_end(element.to_end().name())
                    .map_err(|err| xml_error(&err))?;
                elements.push(Element {
                    name,
                    attrs,
                    inner_xml: source
                        .get(
                            usize::try_from(span.start).unwrap_or(usize::MAX)
                                ..usize::try_from(span.end).unwrap_or(usize::MAX),
                        )
                        .ok_or_else(|| CotError::Xml("invalid element span".into()))?
                        .to_owned(),
                });
            }
            XmlEvent::Empty(element) => elements.push(Element {
                name: decode_name(&element)?,
                attrs: attributes(&element)?,
                inner_xml: String::new(),
            }),
            XmlEvent::End(element) if element.local_name().as_ref() == b"detail" => break,
            XmlEvent::Eof => return Err(CotError::Xml("unclosed <detail>".into())),
            _ => {}
        }
    }
    Ok(Detail { elements })
}

fn attribute(start: &BytesStart<'_>, name: &str) -> Result<Option<String>, CotError> {
    let Some(attr) = start
        .try_get_attribute(name)
        .map_err(|err| CotError::Xml(err.to_string()))?
    else {
        return Ok(None);
    };
    attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
        .map(|value| Some(value.into_owned()))
        .map_err(|err| CotError::Xml(err.to_string()))
}

fn attributes(start: &BytesStart<'_>) -> Result<Vec<(String, String)>, CotError> {
    start
        .attributes()
        .map(|attr| {
            let attr = attr.map_err(|err| CotError::Xml(err.to_string()))?;
            let name = String::from_utf8(attr.key.local_name().as_ref().to_vec())
                .map_err(|err| CotError::Xml(err.to_string()))?;
            validate_name(&name)?;
            let value = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|err| CotError::Xml(err.to_string()))?
                .into_owned();
            Ok((name, value))
        })
        .collect()
}

fn decode_name(element: &BytesStart<'_>) -> Result<String, CotError> {
    let name = String::from_utf8(element.name().local_name().as_ref().to_vec())
        .map_err(|err| CotError::Xml(err.to_string()))?;
    validate_name(&name)?;
    Ok(name)
}

/// Reject names that cannot be written back as XML.
fn validate_name(name: &str) -> Result<(), CotError> {
    let mut chars = name.chars();
    let first = chars
        .next()
        .ok_or_else(|| CotError::Xml("empty XML name".into()))?;
    let start_ok = first == '_' || first == ':' || first.is_ascii_alphabetic() || !first.is_ascii();
    let rest_ok = chars.all(|ch| {
        ch == '_'
            || ch == ':'
            || ch == '-'
            || ch == '.'
            || ch.is_ascii_alphanumeric()
            || !ch.is_ascii()
    });
    if start_ok && rest_ok {
        Ok(())
    } else {
        Err(CotError::Xml(format!("invalid XML name: {name:?}")))
    }
}

pub(crate) fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

fn parse_time(value: &str) -> Result<CotTime, CotError> {
    value.parse().map_err(|_| CotError::BadTime(value.into()))
}

fn xml_error(err: &quick_xml::Error) -> CotError {
    CotError::Xml(err.to_string())
}
