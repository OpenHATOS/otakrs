//! Optional `tokio_util` codec adapter.

use crate::frame::{FrameError, Payload, ProtocolVersion, StreamDecoder, stream_encode};
use bytes::BytesMut;
use otak_cot::Event;
use tokio_util::codec::{Decoder, Encoder};

/// Buffered stream codec over [`StreamDecoder`].
#[derive(Debug, Default)]
pub struct TakCodec(StreamDecoder);

impl TakCodec {
    #[must_use]
    pub fn new(version: ProtocolVersion) -> Self {
        Self(StreamDecoder::new(version))
    }

    /// Change version without discarding buffered bytes.
    pub fn set_version(&mut self, version: ProtocolVersion) {
        self.0.set_version(version);
    }

    #[must_use]
    pub fn version(&self) -> ProtocolVersion {
        self.0.version()
    }
}

impl Decoder for TakCodec {
    type Item = Payload;
    type Error = FrameError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Payload>, FrameError> {
        loop {
            if let Some(result) = self.0.next() {
                return result.map(Some);
            }
            if src.is_empty() {
                return Ok(None);
            }
            let chunk = src.split_to(src.len());
            self.0.push(&chunk);
        }
    }
}

impl Encoder<&Event> for TakCodec {
    type Error = FrameError;

    fn encode(&mut self, item: &Event, dst: &mut BytesMut) -> Result<(), FrameError> {
        let bytes = stream_encode(item, self.0.version())?;
        dst.extend_from_slice(&bytes);
        Ok(())
    }
}
