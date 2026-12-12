//! Repeated `0xBF <varint length> <TakMessage>` frames.

use super::{FrameError, MAX_FRAME_LEN, Payload, decode_message};

/// Decode one frame, retaining incomplete input.
pub(super) fn next(buf: &mut Vec<u8>) -> Option<Result<Payload, FrameError>> {
    while buf.first().is_some_and(u8::is_ascii_whitespace) {
        buf.remove(0);
    }
    if buf.is_empty() {
        return None;
    }
    if buf[0] != 0xBF {
        let byte = buf[0];
        buf.clear();
        return Some(Err(FrameError::BadMagic(byte)));
    }
    let (length, prefix) = match varint(buf.get(1..).unwrap_or_default()) {
        Ok(Some(decoded)) => decoded,
        Ok(None) => return None,
        Err(error) => {
            buf.clear();
            return Some(Err(error));
        }
    };
    let Ok(length) = usize::try_from(length) else {
        buf.clear();
        return Some(Err(FrameError::TooLarge(usize::MAX)));
    };
    if length > MAX_FRAME_LEN {
        buf.clear();
        return Some(Err(FrameError::TooLarge(length)));
    }
    let total = 1 + prefix + length;
    if buf.len() < total {
        return None;
    }
    let frame: Vec<u8> = buf.drain(..total).collect();
    Some(decode_message(&frame[1 + prefix..]))
}

/// Ok(Some((value, byte length))) or Ok(None) when more bytes are needed.
fn varint(bytes: &[u8]) -> Result<Option<(u64, usize)>, FrameError> {
    let mut value = 0_u64;
    for (index, byte) in bytes.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7F) << (index * 7);
        if byte & 0x80 == 0 {
            return Ok(Some((value, index + 1)));
        }
    }
    if bytes.len() >= 10 {
        return Err(FrameError::BadVarint);
    }
    Ok(None)
}
