#![doc = include_str!("../README.md")]

pub mod config;
pub mod store;

pub use config::ServerConfig;
pub use store::{
    CoreError, EVENTS_TABLE, Group, GroupDirection, IDS_TABLE, SCHEMA_VERSION, ServerStore,
    StoredEvent, User,
};
