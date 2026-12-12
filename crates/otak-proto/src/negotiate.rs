//! Sans-IO version negotiation state machines.

use crate::control::{self, Control};
use crate::frame::ProtocolVersion;
use otak_cot::{CotTime, Event};

/// What the caller should do next.
#[derive(Debug, Clone, PartialEq)]
pub enum NegotiationStep {
    /// Not a control message; deliver it to the application.
    Pass,
    Send(Event),
    /// Write the event in the current version, then switch.
    SendThenSwitch(Event, ProtocolVersion),
    Switch(ProtocolVersion),
    Consumed,
}

/// Client half of the handshake.
#[derive(Debug, Clone)]
pub struct ClientNegotiator {
    preferred: ProtocolVersion,
    version: ProtocolVersion,
    greeted: bool,
}

impl ClientNegotiator {
    #[must_use]
    pub fn new(preferred: ProtocolVersion) -> Self {
        Self {
            preferred,
            version: ProtocolVersion::V0,
            greeted: false,
        }
    }

    #[must_use]
    pub fn version(&self) -> ProtocolVersion {
        self.version
    }

    /// Handle one received event.
    pub fn on_event(&mut self, event: &Event, now: CotTime) -> NegotiationStep {
        let Some(control) = control::classify(event) else {
            return NegotiationStep::Pass;
        };
        match control {
            Control::VersionOffer(versions) => {
                if self.greeted {
                    return NegotiationStep::Consumed;
                }
                self.greeted = true;
                if self.preferred == ProtocolVersion::V1 && versions.contains(&1) {
                    NegotiationStep::Send(control::takp_q(1, now))
                } else {
                    NegotiationStep::Consumed
                }
            }
            Control::Response(true) if self.preferred == ProtocolVersion::V1 => {
                if self.version == ProtocolVersion::V1 {
                    NegotiationStep::Consumed
                } else {
                    self.version = ProtocolVersion::V1;
                    NegotiationStep::Switch(ProtocolVersion::V1)
                }
            }
            _ => NegotiationStep::Consumed,
        }
    }
}

/// Server half of the handshake.
#[derive(Debug, Clone)]
pub struct ServerNegotiator {
    supported: Vec<u32>,
    server_uid: String,
    version: ProtocolVersion,
    greeted: bool,
}

impl ServerNegotiator {
    #[must_use]
    pub fn new(supported: &[u32], server_uid: &str) -> Self {
        Self {
            supported: supported.to_vec(),
            server_uid: server_uid.into(),
            version: ProtocolVersion::V0,
            greeted: false,
        }
    }

    #[must_use]
    pub fn version(&self) -> ProtocolVersion {
        self.version
    }

    /// One-time greeting to send on connect.
    pub fn greeting(&mut self, now: CotTime) -> Option<Event> {
        if self.greeted {
            return None;
        }
        self.greeted = true;
        Some(control::takp_v(&self.server_uid, &self.supported, now))
    }

    /// Handle one received event.
    pub fn on_event(&mut self, event: &Event, now: CotTime) -> NegotiationStep {
        match control::classify(event) {
            None => NegotiationStep::Pass,
            Some(Control::Request(version)) => {
                if version == 1 && self.supported.contains(&1) {
                    self.version = ProtocolVersion::V1;
                    NegotiationStep::SendThenSwitch(control::takp_r(true, now), ProtocolVersion::V1)
                } else {
                    NegotiationStep::Send(control::takp_r(false, now))
                }
            }
            Some(Control::Ping) => NegotiationStep::Send(control::pong(now)),
            Some(_) => NegotiationStep::Consumed,
        }
    }
}
