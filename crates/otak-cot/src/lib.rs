#![doc = include_str!("../README.md")]

mod cot_type;
pub mod geochat;
pub use cot_type::{Affiliation, CotType, Dimension};
mod drawing;
pub use drawing::{Drawing, Feature, Kind, Vertex};
mod error;
pub use error::CotError;
mod event;
pub use event::{
    Contact, Detail, Element, Event, EventBuilder, Group, Point, PrecisionLocation, Status,
    TYPED_ELEMENTS, Takv, Track, UNKNOWN, is_unknown,
};
mod pin;
pub use pin::Pin;
#[cfg(feature = "proptest")]
pub mod arb;
mod time;
pub use time::{CotTime, InvalidTime};
mod xml;
pub use xml::MAX_EVENT_LEN;
