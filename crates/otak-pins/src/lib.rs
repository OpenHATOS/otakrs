//! Shared HTTP contract and configuration for the standalone map service.
use serde::{Deserialize, Serialize};
use std::{env, fs, io};

pub const PATH: &str = "/otak/api/v1/pins";
pub const FEATURES: &str = "/otak/api/v1/features";
pub const DEFAULT_ADDRESS: &str = "127.0.0.1:8090";
pub const PAGE_SIZE: usize = 256;

#[derive(Serialize, Deserialize)]
pub struct Record {
    pub id: i64,
    pub xml: String,
}

/// Read an optional shared token without putting it on the command line.
///
/// # Errors
/// Returns an error if the configured file is unreadable or the token is invalid.
pub fn token() -> io::Result<Option<String>> {
    let Some(path) = env::var_os("OTAK_TOKEN_FILE") else {
        return Ok(None);
    };
    let content = fs::read_to_string(path)?;
    let value = content.trim();
    if value.len() < 32 || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "OTAK_TOKEN_FILE must contain at least 32 printable ASCII characters without spaces",
        ));
    }
    Ok(Some(value.to_owned()))
}
