#![doc = include_str!("../README.md")]

use otak_client::ClientState;
use otak_cot::{CotTime, Event};
use otak_proto::{ProtocolVersion, StreamDecoder, stream_encode};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

/// Stable JSON representation of a `CoT` event across the JS/Wasm boundary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WasmEventJson {
    pub uid: String,
    pub cot_type: String,
    pub how: String,
    pub time_ms: i64,
    pub stale_ms: i64,
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub xml: String,
}

impl From<&Event> for WasmEventJson {
    fn from(event: &Event) -> Self {
        Self {
            uid: event.uid.clone(),
            cot_type: event.cot_type.clone(),
            how: event.how.clone(),
            time_ms: event.time.unix_ms(),
            stale_ms: event.stale.unix_ms(),
            lat: event.point.lat,
            lon: event.point.lon,
            hae: event.point.hae,
            xml: event.to_xml(),
        }
    }
}

/// Embeddable WebAssembly TAK v1 client holding [`ClientState`] and a binary v1 [`StreamDecoder`].
#[wasm_bindgen]
pub struct OtakWasmClient {
    state: ClientState,
    decoder: StreamDecoder,
}

#[wasm_bindgen]
impl OtakWasmClient {
    /// Create a new Wasm TAK client with local `uid` and `callsign`.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(uid: &str, callsign: &str) -> Self {
        Self {
            state: ClientState::new(uid, callsign),
            decoder: StreamDecoder::new(ProtocolVersion::V1),
        }
    }

    /// Build the `application/x-www-form-urlencoded` request body for `POST /oauth/token`.
    #[must_use]
    pub fn login_form_body(username: &str, password: &str) -> String {
        format!(
            "grant_type=password&username={}&password={}",
            url_encode(username),
            url_encode(password)
        )
    }

    /// Convert an HTTP(S) base URL into the `/takproto/1` WebSocket endpoint URL.
    #[must_use]
    pub fn connect_url(base_url: &str) -> String {
        let trimmed = base_url.trim_end_matches('/');
        let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = trimmed.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            trimmed.to_owned()
        };
        format!("{ws_base}/takproto/1")
    }

    /// Feed raw binary TAK v1 WebSocket frame bytes into the client decoder and state engine.
    ///
    /// Returns a JSON array of decoded [`WasmEventJson`] objects.
    ///
    /// # Errors
    /// Returns an error string if the binary TAK v1 frame is malformed.
    pub fn on_frame(&mut self, bytes: &[u8], now_ms: f64) -> Result<String, String> {
        #[allow(clippy::cast_possible_truncation)]
        let now = CotTime::from_unix_ms(now_ms as i64).unwrap_or(CotTime::UNIX_EPOCH);
        self.decoder.push(bytes);
        let mut events = Vec::new();
        while let Some(res) = self.decoder.next() {
            let payload = res.map_err(|err| err.to_string())?;
            let event = payload.event();
            let _ = self.state.ingest(event, now);
            events.push(WasmEventJson::from(event));
        }
        serde_json::to_string(&events).map_err(|err| err.to_string())
    }

    /// Parse a `CoT` XML event string and encode it as a binary TAK v1 frame for `WebSocket.send()`.
    ///
    /// # Errors
    /// Returns an error string if XML parsing or v1 encoding fails.
    pub fn encode_xml_to_v1(&self, xml: &str) -> Result<Vec<u8>, String> {
        let _ = &self.state;
        let event = Event::from_xml(xml).map_err(|err| err.to_string())?;
        stream_encode(&event, ProtocolVersion::V1).map_err(|err| err.to_string())
    }

    /// Build a `CoT` point marker and encode it as a binary TAK v1 frame.
    ///
    /// # Errors
    /// Returns an error string if the coordinates are invalid or v1 encoding fails.
    pub fn encode_pin_to_v1(
        &self,
        uid: &str,
        callsign: &str,
        cot_type: &str,
        lat: f64,
        lon: f64,
        now_ms: f64,
    ) -> Result<Vec<u8>, String> {
        let _ = &self.state;
        #[allow(clippy::cast_possible_truncation)]
        let now = CotTime::from_unix_ms(now_ms as i64).unwrap_or(CotTime::UNIX_EPOCH);
        let stale = CotTime::from_unix_ms(now.unix_ms() + 3_600_000).unwrap_or(now);
        let mut event = Event::builder(uid, cot_type)
            .how("h-g-i-g-o")
            .time(now)
            .point(otak_cot::Point {
                lat,
                lon,
                hae: 0.0,
                ce: 10.0,
                le: 10.0,
            })
            .build()
            .map_err(|err| err.to_string())?;
        event.stale = stale;
        event.detail = otak_cot::Detail {
            elements: vec![otak_cot::Element {
                name: "contact".into(),
                attrs: vec![("callsign".into(), callsign.into())],
                inner_xml: String::new(),
            }],
        };
        stream_encode(&event, ProtocolVersion::V1).map_err(|err| err.to_string())
    }

    /// Build a `GeoChat` (`b-t-f`) event and encode it as a binary TAK v1 frame.
    ///
    /// # Errors
    /// Returns an error string if v1 encoding fails.
    pub fn encode_geochat_to_v1(
        &self,
        room: &str,
        sender_callsign: &str,
        sender_uid: &str,
        text: &str,
        now_ms: f64,
    ) -> Result<Vec<u8>, String> {
        let _ = &self.state;
        #[allow(clippy::cast_possible_truncation)]
        let now = CotTime::from_unix_ms(now_ms as i64).unwrap_or(CotTime::UNIX_EPOCH);
        let event = otak_cot::geochat::message(room, sender_callsign, sender_uid, text, now);
        stream_encode(&event, ProtocolVersion::V1).map_err(|err| err.to_string())
    }

    /// Serialize currently active SA units as JSON.
    #[must_use]
    pub fn units_json(&self) -> String {
        serde_json::to_string(self.state.units()).unwrap_or_else(|_| "{}".into())
    }

    /// Serialize currently tracked markers and drawings as JSON.
    #[must_use]
    pub fn markers_json(&self) -> String {
        serde_json::to_string(self.state.markers()).unwrap_or_else(|_| "{}".into())
    }

    /// Remove stale units and markers at `now_ms`, returning the total count pruned.
    pub fn prune_stale(&mut self, now_ms: f64) -> usize {
        #[allow(clippy::cast_possible_truncation)]
        let now = CotTime::from_unix_ms(now_ms as i64).unwrap_or(CotTime::UNIX_EPOCH);
        let report = self.state.prune_stale(now);
        report.expired_units.len() + report.expired_markers.len()
    }
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}
