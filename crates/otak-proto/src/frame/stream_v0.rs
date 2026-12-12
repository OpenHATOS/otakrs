//! Concatenated `<event>` documents split on `</event>`.

use super::{FrameError, MAX_FRAME_LEN, Payload};
use otak_cot::Event;

const CLOSE: &[u8] = b"</event>";

/// Split one event from the front of `buf`, leaving the remainder.
pub(super) fn next(buf: &mut Vec<u8>) -> Option<Result<Payload, FrameError>> {
    loop {
        if buf.starts_with(b"\xEF\xBB\xBF") {
            buf.drain(..3);
        }
        while buf.first().is_some_and(u8::is_ascii_whitespace) {
            buf.remove(0);
        }
        if buf.starts_with(b"<?xml") {
            let Some(end) = find(buf, b"?>") else {
                return if buf.len() > MAX_FRAME_LEN {
                    buf.clear();
                    Some(Err(FrameError::TooLarge(buf.len())))
                } else {
                    None
                };
            };
            buf.drain(..end + 2);
            continue;
        }
        break;
    }
    if buf.is_empty() {
        return None;
    }
    if buf[0] != b'<' {
        let byte = buf[0];
        buf.clear();
        return Some(Err(FrameError::BadMagic(byte)));
    }
    match find_close(buf) {
        Some(end) => {
            let event_bytes: Vec<u8> = buf.drain(..end).collect();
            Some(parse(&event_bytes))
        }
        None if buf.len() >= MAX_FRAME_LEN => {
            buf.clear();
            Some(Err(FrameError::TooLarge(MAX_FRAME_LEN)))
        }
        None => None,
    }
}

fn parse(bytes: &[u8]) -> Result<Payload, FrameError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| FrameError::Cot(otak_cot::CotError::Xml("non-UTF-8 event".into())))?;
    Event::from_xml(text)
        .map(Payload::Xml)
        .map_err(FrameError::Cot)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Position just after `</event>`, ignoring CDATA and comments.
fn find_close(buf: &[u8]) -> Option<usize> {
    let mut index = 0;
    while index < buf.len() {
        let rest = &buf[index..];
        if rest.starts_with(b"<![CDATA[") {
            index += 9 + find(&rest[9..], b"]]>")?;
            continue;
        }
        if rest.starts_with(b"<!--") {
            index += 4 + find(&rest[4..], b"-->")?;
            continue;
        }
        if rest.starts_with(CLOSE) {
            return Some(index + CLOSE.len());
        }
        index += 1;
    }
    None
}
