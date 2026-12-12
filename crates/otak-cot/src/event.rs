use crate::CotTime;
use crate::error::CotError;

/// Unknown elevation or circular error, as emitted by ATAK.
pub const UNKNOWN: f64 = 9_999_999.0;

/// The XML and protobuf encodings use different unknown sentinels.
#[must_use]
pub fn is_unknown(value: f64) -> bool {
    value >= 999_999.0
}

/// Geographic point of a `CoT` event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub ce: f64,
    pub le: f64,
}

impl Default for Point {
    fn default() -> Self {
        Self {
            lat: 0.0,
            lon: 0.0,
            hae: UNKNOWN,
            ce: UNKNOWN,
            le: UNKNOWN,
        }
    }
}

/// One direct child of `<detail>`. `inner_xml` is the verbatim text between its tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub inner_xml: String,
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.attr(name)?.parse().ok()
    }

    fn text(&self, name: &str) -> Option<String> {
        self.attr(name).map(ToOwned::to_owned)
    }
}

/// Lossless detail children in document order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Detail {
    pub elements: Vec<Element>,
}

impl Element {
    /// Serialize this element with escaped attribute values.
    #[must_use]
    pub fn to_xml(&self) -> String {
        let mut out = String::with_capacity(self.inner_xml.len() + 32);
        out.push('<');
        out.push_str(&self.name);
        for (name, value) in &self.attrs {
            crate::xml::push_attr(&mut out, name, value);
        }
        if self.inner_xml.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            out.push_str(&self.inner_xml);
            out.push_str("</");
            out.push_str(&self.name);
            out.push('>');
        }
        out
    }
}

/// Order used when typed fields return to XML.
pub const TYPED_ELEMENTS: [&str; 6] = [
    "contact",
    "__group",
    "precisionlocation",
    "status",
    "takv",
    "track",
];

impl Detail {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Element> {
        self.elements.iter().find(|element| element.name == name)
    }

    pub fn upsert(&mut self, element: Element) {
        if let Some(existing) = self
            .elements
            .iter_mut()
            .find(|existing| existing.name == element.name)
        {
            *existing = element;
        } else {
            self.elements.push(element);
        }
    }

    #[must_use]
    pub fn contact(&self) -> Option<Contact> {
        let element = self.get("contact")?;
        Some(Contact {
            endpoint: element.text("endpoint"),
            callsign: element.text("callsign"),
        })
    }

    #[must_use]
    pub fn group(&self) -> Option<Group> {
        let element = self.get("__group")?;
        Some(Group {
            name: element.text("name"),
            role: element.text("role"),
        })
    }

    #[must_use]
    pub fn status(&self) -> Option<Status> {
        let battery = self.get("status")?.attr("battery")?.parse().ok()?;
        Some(Status {
            battery: Some(battery),
        })
    }

    #[must_use]
    pub fn takv(&self) -> Option<Takv> {
        let element = self.get("takv")?;
        Some(Takv {
            device: element.text("device"),
            platform: element.text("platform"),
            os: element.text("os"),
            version: element.text("version"),
        })
    }

    #[must_use]
    pub fn track(&self) -> Option<Track> {
        let element = self.get("track")?;
        Some(Track {
            speed: element.number("speed"),
            course: element.number("course"),
        })
    }

    #[must_use]
    pub fn precision_location(&self) -> Option<PrecisionLocation> {
        let element = self.get("precisionlocation")?;
        Some(PrecisionLocation {
            geopointsrc: element.text("geopointsrc"),
            altsrc: element.text("altsrc"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub endpoint: Option<String>,
    pub callsign: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: Option<String>,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub battery: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takv {
    pub device: Option<String>,
    pub platform: Option<String>,
    pub os: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub speed: Option<f64>,
    pub course: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrecisionLocation {
    pub geopointsrc: Option<String>,
    pub altsrc: Option<String>,
}

/// `CoT` event shared by the XML and protobuf codecs.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub version: String,
    pub uid: String,
    pub cot_type: String,
    pub how: String,
    pub time: CotTime,
    pub start: CotTime,
    pub stale: CotTime,
    pub access: Option<String>,
    pub qos: Option<String>,
    pub opex: Option<String>,
    pub caveat: Option<String>,
    pub releaseable_to: Option<String>,
    pub point: Point,
    pub detail: Detail,
}

/// Builder with a five-minute validity window by default.
#[derive(Debug, Clone)]
pub struct EventBuilder {
    event: Result<Event, CotError>,
    stale_after: Option<i64>,
}

impl Event {
    /// Copy whose typed detail elements come first, in schema order.
    #[must_use]
    pub fn semantic(&self) -> Self {
        let mut event = self.clone();
        let mut ordered: Vec<Element> = Vec::with_capacity(event.detail.elements.len());
        for name in TYPED_ELEMENTS {
            ordered.extend(
                event
                    .detail
                    .elements
                    .iter()
                    .filter(|element| element.name == name)
                    .cloned(),
            );
        }
        ordered.extend(
            event
                .detail
                .elements
                .iter()
                .filter(|element| !TYPED_ELEMENTS.contains(&element.name.as_str()))
                .cloned(),
        );
        event.detail.elements = ordered;
        event
    }

    #[must_use]
    pub fn builder(uid: &str, cot_type: &str) -> EventBuilder {
        let time = CotTime::UNIX_EPOCH;
        EventBuilder {
            event: Ok(Self {
                version: "2.0".into(),
                uid: uid.into(),
                cot_type: cot_type.into(),
                how: "m-g".into(),
                time,
                start: time,
                stale: time,
                access: None,
                qos: None,
                opex: None,
                caveat: None,
                releaseable_to: None,
                point: Point::default(),
                detail: Detail::default(),
            }),
            stale_after: Some(300_000),
        }
    }
}

impl EventBuilder {
    #[must_use]
    pub fn point(mut self, point: Point) -> Self {
        if let Ok(event) = &mut self.event {
            event.point = point;
        }
        self
    }

    #[must_use]
    pub fn how(mut self, how: &str) -> Self {
        if let Ok(event) = &mut self.event {
            event.how = how.into();
        }
        self
    }

    #[must_use]
    pub fn time(mut self, time: CotTime) -> Self {
        if let Ok(event) = &mut self.event {
            event.time = time;
            event.start = time;
        }
        self
    }

    /// Milliseconds added to the start instant for the stale instant.
    #[must_use]
    pub fn stale_after(mut self, ms: i64) -> Self {
        self.stale_after = Some(ms);
        self
    }

    #[must_use]
    pub fn detail(mut self, detail: Detail) -> Self {
        if let Ok(event) = &mut self.event {
            event.detail = detail;
        }
        self
    }

    /// # Errors
    /// Returns a time or coordinate error if the event cannot be represented.
    pub fn build(self) -> Result<Event, CotError> {
        let mut event = self.event?;
        for (name, value) in [("lat", event.point.lat), ("lon", event.point.lon)] {
            if !value.is_finite() {
                return Err(CotError::BadNumber {
                    attr: name,
                    value: value.to_string(),
                });
            }
        }
        let stale = event
            .time
            .unix_ms()
            .checked_add(self.stale_after.unwrap_or(300_000))
            .ok_or_else(|| CotError::BadTime("stale".into()))?;
        event.stale =
            CotTime::from_unix_ms(stale).map_err(|_| CotError::BadTime("stale".into()))?;
        Ok(event)
    }
}
