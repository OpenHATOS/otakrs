#![doc = include_str!("../README.md")]

#[allow(clippy::all, clippy::pedantic, rustdoc::all, missing_docs)]
pub mod v1 {
    include!(concat!(
        env!("OUT_DIR"),
        "/atakmap.commoncommo.protobuf.v1.rs"
    ));
}

pub use v1::*;

mod convert;
pub use convert::{ConvertError, from_tak_message, to_tak_message};
