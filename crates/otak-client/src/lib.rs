#![doc = include_str!("../README.md")]

use otak_cot::{CotTime, Event};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Runtime-agnostic transport interface for sending and polling `CoT` events.
///
/// Implementations may wrap TCP/mTLS streams, UDP multicast sockets, `WebSockets`, or in-memory channels.
pub trait Transport {
    /// Transport-specific error type.
    type Error;

    /// Queue or send one outbound `CoT` event.
    ///
    /// # Errors
    /// Returns `Self::Error` if the transport cannot accept the event.
    fn send(&mut self, event: &Event) -> Result<(), Self::Error>;

    /// Poll for the next available inbound `CoT` event without blocking.
    ///
    /// # Errors
    /// Returns `Self::Error` on framing or transport failure.
    fn poll_recv(&mut self) -> Result<Option<Event>, Self::Error>;
}

/// Connection session lifecycle for a TAK client.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SessionState {
    #[default]
    Disconnected,
    Connecting,
    Connected {
        server_uid: Option<String>,
    },
    Reconnecting {
        attempt: u32,
    },
}

/// Live Situational Awareness (SA) unit / contact tracked by the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitRecord {
    pub uid: String,
    pub callsign: String,
    pub team: Option<String>,
    pub role: Option<String>,
    pub cot_type: String,
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub last_seen_ms: i64,
    pub stale_ms: i64,
}

/// Map marker or drawing tracked by the client (`b-m-p-*` pins or `u-d-*` shapes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkerRecord {
    pub uid: String,
    pub label: String,
    pub cot_type: String,
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub stale_ms: i64,
    pub is_drawing: bool,
}

/// One `GeoChat` message inside a room thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub uid: String,
    pub room: String,
    pub sender_callsign: String,
    pub sender_uid: Option<String>,
    pub text: String,
    pub timestamp_ms: i64,
}

/// `GeoChat` room history and unread counter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRoom {
    pub name: String,
    pub messages: Vec<ChatMessage>,
    pub unread: usize,
}

/// Classification of an ingested `CoT` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestOutcome {
    UnitUpdated(String),
    MarkerUpdated(String),
    ChatReceived { room: String, uid: String },
    Ignored,
}

/// UIDs removed during [`ClientState::prune_stale`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneReport {
    pub expired_units: Vec<String>,
    pub expired_markers: Vec<String>,
}

/// Complete, UI-independent state of a TAK client session.
#[derive(Debug, Clone, Default)]
pub struct ClientState {
    pub self_uid: String,
    pub self_callsign: String,
    pub session: SessionState,
    units: BTreeMap<String, UnitRecord>,
    markers: BTreeMap<String, MarkerRecord>,
    rooms: BTreeMap<String, ChatRoom>,
}

impl ClientState {
    /// Create a new client state for a local identity.
    #[must_use]
    pub fn new(self_uid: impl Into<String>, self_callsign: impl Into<String>) -> Self {
        Self {
            self_uid: self_uid.into(),
            self_callsign: self_callsign.into(),
            session: SessionState::Disconnected,
            units: BTreeMap::new(),
            markers: BTreeMap::new(),
            rooms: BTreeMap::new(),
        }
    }

    /// Transition session to [`SessionState::Connecting`].
    pub fn begin_connect(&mut self) {
        self.session = SessionState::Connecting;
    }

    /// Transition session to [`SessionState::Connected`].
    pub fn on_connected(&mut self, server_uid: Option<String>) {
        self.session = SessionState::Connected { server_uid };
    }

    /// Transition session to [`SessionState::Reconnecting`], incrementing the attempt count.
    pub fn on_reconnecting(&mut self) {
        let next = match self.session {
            SessionState::Reconnecting { attempt } => attempt.saturating_add(1),
            _ => 1,
        };
        self.session = SessionState::Reconnecting { attempt: next };
    }

    /// Transition session to [`SessionState::Disconnected`].
    pub fn on_disconnected(&mut self) {
        self.session = SessionState::Disconnected;
    }

    /// Live SA units keyed by UID.
    #[must_use]
    pub fn units(&self) -> &BTreeMap<String, UnitRecord> {
        &self.units
    }

    /// Map markers and drawings keyed by UID.
    #[must_use]
    pub fn markers(&self) -> &BTreeMap<String, MarkerRecord> {
        &self.markers
    }

    /// `GeoChat` rooms keyed by room name.
    #[must_use]
    pub fn rooms(&self) -> &BTreeMap<String, ChatRoom> {
        &self.rooms
    }

    /// Mark all messages in `room` as read.
    pub fn mark_room_read(&mut self, room: &str) {
        if let Some(entry) = self.rooms.get_mut(room) {
            entry.unread = 0;
        }
    }

    /// Total unread `GeoChat` messages across all rooms.
    #[must_use]
    pub fn total_unread(&self) -> usize {
        self.rooms.values().map(|r| r.unread).sum()
    }

    /// Ingest one incoming `CoT` event into the appropriate store (`GeoChat`, marker/drawing, or SA unit).
    pub fn ingest(&mut self, event: &Event, now: CotTime) -> IngestOutcome {
        if event.cot_type == "b-t-f" {
            return self.ingest_chat(event);
        }
        if event.cot_type.starts_with("b-m-p-") || event.cot_type.starts_with("u-d-") {
            let label = detail_attr(event, "contact", "callsign")
                .unwrap_or(&event.uid)
                .to_owned();
            let record = MarkerRecord {
                uid: event.uid.clone(),
                label,
                cot_type: event.cot_type.clone(),
                lat: event.point.lat,
                lon: event.point.lon,
                hae: event.point.hae,
                stale_ms: event.stale.unix_ms(),
                is_drawing: event.cot_type.starts_with("u-d-"),
            };
            self.markers.insert(event.uid.clone(), record);
            return IngestOutcome::MarkerUpdated(event.uid.clone());
        }
        if event.cot_type.starts_with("a-") {
            let callsign = detail_attr(event, "contact", "callsign")
                .unwrap_or(&event.uid)
                .to_owned();
            let team = detail_attr(event, "__group", "name").map(ToOwned::to_owned);
            let role = detail_attr(event, "__group", "role").map(ToOwned::to_owned);
            let record = UnitRecord {
                uid: event.uid.clone(),
                callsign,
                team,
                role,
                cot_type: event.cot_type.clone(),
                lat: event.point.lat,
                lon: event.point.lon,
                hae: event.point.hae,
                last_seen_ms: now.unix_ms(),
                stale_ms: event.stale.unix_ms(),
            };
            self.units.insert(event.uid.clone(), record);
            return IngestOutcome::UnitUpdated(event.uid.clone());
        }
        IngestOutcome::Ignored
    }

    fn ingest_chat(&mut self, event: &Event) -> IngestOutcome {
        let room = detail_attr(event, "__chat", "chatroom")
            .unwrap_or("All Chat Rooms")
            .to_owned();
        let sender_callsign = detail_attr(event, "__chat", "senderCallsign")
            .unwrap_or("unknown")
            .to_owned();
        let sender_uid = detail_attr(event, "link", "uid").map(ToOwned::to_owned);
        let text = event
            .detail
            .elements
            .iter()
            .find(|el| el.name == "remarks")
            .map(|el| el.inner_xml.clone())
            .unwrap_or_default();

        let entry = self.rooms.entry(room.clone()).or_insert_with(|| ChatRoom {
            name: room.clone(),
            messages: Vec::new(),
            unread: 0,
        });
        entry.messages.push(ChatMessage {
            uid: event.uid.clone(),
            room: room.clone(),
            sender_callsign,
            sender_uid,
            text,
            timestamp_ms: event.time.unix_ms(),
        });
        entry.unread += 1;
        IngestOutcome::ChatReceived {
            room,
            uid: event.uid.clone(),
        }
    }

    /// Remove all units and markers whose `stale_ms <= now.unix_ms()`.
    pub fn prune_stale(&mut self, now: CotTime) -> PruneReport {
        let cutoff = now.unix_ms();
        let mut report = PruneReport::default();

        let expired_units: Vec<String> = self
            .units
            .iter()
            .filter(|(_, u)| u.stale_ms <= cutoff)
            .map(|(uid, _)| uid.clone())
            .collect();
        for uid in &expired_units {
            self.units.remove(uid);
        }
        report.expired_units = expired_units;

        let expired_markers: Vec<String> = self
            .markers
            .iter()
            .filter(|(_, m)| m.stale_ms <= cutoff)
            .map(|(uid, _)| uid.clone())
            .collect();
        for uid in &expired_markers {
            self.markers.remove(uid);
        }
        report.expired_markers = expired_markers;

        report
    }

    /// Drain all currently available events from `transport` and ingest them.
    ///
    /// # Errors
    /// Propagates any transport error returned by [`Transport::poll_recv`].
    pub fn drive_transport<T: Transport>(
        &mut self,
        transport: &mut T,
        now: CotTime,
    ) -> Result<Vec<IngestOutcome>, T::Error> {
        let mut outcomes = Vec::new();
        while let Some(event) = transport.poll_recv()? {
            outcomes.push(self.ingest(&event, now));
        }
        Ok(outcomes)
    }
}

fn detail_attr<'a>(event: &'a Event, element_name: &str, attr_name: &str) -> Option<&'a str> {
    event
        .detail
        .elements
        .iter()
        .find(|el| el.name == element_name)
        .and_then(|el| {
            el.attrs
                .iter()
                .find(|(k, _)| k == attr_name)
                .map(|(_, v)| v.as_str())
        })
}
