#![doc = include_str!("../README.md")]

mod client;
mod config;
mod error;
mod mesh;
mod server;
mod tls;

pub use client::{Connection, connect};
pub use config::{
    ConnectionConfig, DEFAULT_MESH_GROUP, DEFAULT_MESH_PORT, Identity, MeshConfig, ServerTls,
    TlsConfig,
};
pub use error::NetError;
pub use mesh::MeshSocket;
pub use server::{accept, accept_plain};
