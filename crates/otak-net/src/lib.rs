#![doc = include_str!("../README.md")]

mod client;
mod config;
mod error;
mod mesh;
mod reconnect;
mod server;
mod tls;

pub use client::{Connection, connect};
pub use config::{
    BackoffConfig, ConnectionConfig, DEFAULT_MESH_GROUP, DEFAULT_MESH_PORT, Identity,
    KeepaliveConfig, MeshConfig, ReconnectConfig, ServerTls, TlsConfig,
};
pub use error::NetError;
pub use mesh::MeshSocket;
pub use reconnect::ReconnectingClient;
pub use server::{accept, accept_plain};
