//! Mesh and stream framing for `CoT` XML and TAK Protocol v1.

mod mesh;
mod stream_v0;
mod stream_v1;

pub use mesh::{mesh_decode, mesh_encode};

use crate::convert::{ConvertError, from_tak_message};
use crate::v1::TakMessage;
use otak_cot::{CotError, Event};
use prost::Message;

/// Largest accepted frame or v0 event.
pub const MAX_FRAME_LEN: usize = 8 * 1024 * 1024;

/// Wire version of one payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolVersion {
    V0,
    V1,
}

/// Decoded payload with its wire encoding.
#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Xml(Event),
    Proto(Event),
}

impl Payload {
    #[must_use]
    pub fn event(&self) -> &Event {
        match self {
            Self::Xml(event) | Self::Proto(event) => event,
        }
    }

    #[must_use]
    pub fn into_event(self) -> Event {
        match self {
            Self::Xml(event) | Self::Proto(event) => event,
        }
    }
}

/// Framing failure. Every error discards the offending buffered bytes.
#[derive(Debug)]
#[non_exhaustive]
pub enum FrameError {
    TooLarge(usize),
    BadMagic(u8),
    BadVarint,
    Cot(CotError),
    Proto(prost::DecodeError),
    Encode(prost::EncodeError),
    Convert(ConvertError),
    Io(String),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(len) => write!(f, "frame length {len} exceeds the limit"),
            Self::BadMagic(byte) => write!(f, "unexpected framing byte {byte:#04x}"),
            Self::BadVarint => f.write_str("invalid or overlong frame length"),
            Self::Cot(err) => write!(f, "{err}"),
            Self::Proto(err) => write!(f, "invalid TAK message: {err}"),
            Self::Encode(err) => write!(f, "cannot encode TAK message: {err}"),
            Self::Convert(err) => write!(f, "{err}"),
            Self::Io(message) => write!(f, "stream I/O error: {message}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<std::io::Error> for FrameError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Buffered decoder for one stream. Incomplete input is retained.
#[derive(Debug, Default)]
pub struct StreamDecoder {
    version: Option<ProtocolVersion>,
    buf: Vec<u8>,
}

impl StreamDecoder {
    #[must_use]
    pub fn new(version: ProtocolVersion) -> Self {
        Self {
            version: Some(version),
            buf: Vec::new(),
        }
    }

    /// Change version without discarding buffered bytes.
    pub fn set_version(&mut self, version: ProtocolVersion) {
        self.version = Some(version);
    }

    #[must_use]
    pub fn version(&self) -> ProtocolVersion {
        self.version.unwrap_or(ProtocolVersion::V0)
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Yield the next complete payload, if any.
    #[allow(clippy::should_implement_trait)] // A pull-based decoder, not an Iterator.
    pub fn next(&mut self) -> Option<Result<Payload, FrameError>> {
        match self.version.unwrap_or(ProtocolVersion::V0) {
            ProtocolVersion::V0 => stream_v0::next(&mut self.buf),
            ProtocolVersion::V1 => stream_v1::next(&mut self.buf),
        }
    }
}

/// Encode one event for a v0 or v1 stream.
///
/// # Errors
/// Returns an error when the event cannot be represented as v1.
pub fn stream_encode(event: &Event, version: ProtocolVersion) -> Result<Vec<u8>, FrameError> {
    match version {
        ProtocolVersion::V0 => {
            let mut bytes = event.to_xml().into_bytes();
            bytes.push(b'\n');
            Ok(bytes)
        }
        ProtocolVersion::V1 => {
            let message = crate::to_tak_message(event).map_err(FrameError::Convert)?;
            let mut bytes = vec![0xBF];
            prost::encoding::encode_varint(message.encoded_len() as u64, &mut bytes);
            message.encode(&mut bytes).map_err(FrameError::Encode)?;
            Ok(bytes)
        }
    }
}

pub(crate) fn decode_message(bytes: &[u8]) -> Result<Payload, FrameError> {
    let message = TakMessage::decode(bytes).map_err(FrameError::Proto)?;
    let event = from_tak_message(&message).map_err(FrameError::Convert)?;
    Ok(Payload::Proto(event))
}
