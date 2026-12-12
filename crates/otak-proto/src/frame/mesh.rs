//! UDP multicast datagrams: `0xBF <version> 0xBF <payload>` or bare XML.

use super::{FrameError, MAX_FRAME_LEN, Payload, ProtocolVersion, decode_message};
use crate::to_tak_message;
use otak_cot::Event;
use prost::Message;

/// Encode one mesh datagram.
///
/// # Errors
/// Returns an error when a v1 payload cannot be represented.
pub fn mesh_encode(event: &Event, version: ProtocolVersion) -> Result<Vec<u8>, FrameError> {
    let mut datagram = vec![0xBF];
    match version {
        ProtocolVersion::V0 => {
            datagram.extend_from_slice(&[0x00, 0xBF]);
            datagram.extend_from_slice(event.to_xml().as_bytes());
        }
        ProtocolVersion::V1 => {
            datagram.extend_from_slice(&[0x01, 0xBF]);
            let message = to_tak_message(event).map_err(FrameError::Convert)?;
            message.encode(&mut datagram).map_err(FrameError::Encode)?;
        }
    }
    Ok(datagram)
}

fn xml(bytes: &[u8]) -> Result<Payload, FrameError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| FrameError::Cot(otak_cot::CotError::Xml("non-UTF-8 datagram".into())))?;
    Event::from_xml(text)
        .map(Payload::Xml)
        .map_err(FrameError::Cot)
}

/// Decode one mesh datagram, including bare XML.
///
/// # Errors
/// Returns an error for malformed framing or payloads.
pub fn mesh_decode(datagram: &[u8]) -> Result<Payload, FrameError> {
    if datagram.len() > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge(datagram.len()));
    }
    let trimmed = datagram.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(datagram);
    let start = trimmed
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .ok_or(FrameError::BadMagic(0))?;
    match &trimmed[start..] {
        [0xBF, 0x00, 0xBF, payload @ ..] => xml(payload),
        [0xBF, 0x01, 0xBF, payload @ ..] => decode_message(payload),
        [0xBF, other, ..] => Err(FrameError::BadMagic(*other)),
        [b'<', ..] => xml(&trimmed[start..]),
        [first, ..] => Err(FrameError::BadMagic(*first)),
        [] => Err(FrameError::BadMagic(0)),
    }
}
