#![doc = include_str!("../README.md")]

#[allow(clippy::all, clippy::pedantic, rustdoc::all, missing_docs)]
pub mod v1 {
    include!(concat!(
        env!("OUT_DIR"),
        "/atakmap.commoncommo.protobuf.v1.rs"
    ));
}

pub use v1::*;

#[cfg(feature = "codec")]
mod codec;
mod control;
mod convert;
pub mod frame;
#[cfg(feature = "codec")]
pub use codec::TakCodec;
pub use control::{Control, classify, ping, pong, takp_q, takp_r, takp_v};
pub use convert::{ConvertError, from_tak_message, to_tak_message};
mod negotiate;
pub use frame::{
    FrameError, MAX_FRAME_LEN, Payload, ProtocolVersion, StreamDecoder, mesh_decode, mesh_encode,
    stream_encode,
};
pub use negotiate::{ClientNegotiator, NegotiationStep, ServerNegotiator};
