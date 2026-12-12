#![doc = include_str!("../README.md")]

mod client;
mod config;
mod error;
mod server;
mod tls;

pub use client::{Connection, connect};
pub use config::{ConnectionConfig, Identity, ServerTls, TlsConfig};
pub use error::NetError;
pub use server::{accept, accept_plain};
