use std::path::{Path, PathBuf};

/// Parsed `server.toml` configuration for `otak-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// HTTP/API bind address (default `127.0.0.1:8080`).
    pub http_bind: String,
    /// Optional mutual-TLS `CoT` stream bind address (e.g. `0.0.0.0:8089`).
    pub mtls_bind: Option<String>,
    /// Optional unauthenticated dev TCP `CoT` stream bind address (e.g. `127.0.0.1:8087`).
    pub insecure_tcp_bind: Option<String>,
    /// Optional enrollment API bind address (e.g. `0.0.0.0:8446`).
    pub enroll_bind: Option<String>,
    /// Path to the persistent database file.
    pub db_path: PathBuf,
    /// Server UID advertised in `t-x-takp-v` greetings.
    pub server_uid: String,
    /// Whether server-side key generation (`/api/tls/makeClientKeyStore`) is enabled.
    pub allow_server_keygen: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            http_bind: "127.0.0.1:8080".into(),
            mtls_bind: None,
            insecure_tcp_bind: None,
            enroll_bind: None,
            db_path: PathBuf::from("otak-pins.redb"),
            server_uid: "otak-server".into(),
            allow_server_keygen: false,
        }
    }
}

impl ServerConfig {
    /// Load `server.toml` from `path`.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or contains invalid syntax/keys.
    pub fn load(path: &Path) -> Result<Self, String> {
        let content =
            std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
        Self::parse(&content).map_err(|err| format!("{}: {err}", path.display()))
    }

    /// Parse `server.toml` contents.
    ///
    /// # Errors
    /// Returns an error on malformed lines or unknown keys.
    pub fn parse(content: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        for (idx, raw) in content.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_comment(raw).trim();
            if line.is_empty() || (line.starts_with('[') && line.ends_with(']')) {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                return Err(format!("line {line_no}: expected `key = value`"));
            };
            let key = raw_key.trim();
            let val = unquote(raw_val.trim())?;
            match key {
                "http_bind" => cfg.http_bind = val,
                "mtls_bind" => cfg.mtls_bind = Some(val),
                "insecure_tcp_bind" => cfg.insecure_tcp_bind = Some(val),
                "enroll_bind" => cfg.enroll_bind = Some(val),
                "db_path" => cfg.db_path = PathBuf::from(val),
                "server_uid" => cfg.server_uid = val,
                "allow_server_keygen" => {
                    cfg.allow_server_keygen = match val.as_str() {
                        "true" => true,
                        "false" => false,
                        other => {
                            return Err(format!(
                                "line {line_no}: expected boolean for `allow_server_keygen`, got `{other}`"
                            ));
                        }
                    };
                }
                other => return Err(format!("line {line_no}: unknown config key `{other}`")),
            }
        }
        Ok(cfg)
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(raw: &str) -> Result<String, String> {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        Ok(raw[1..raw.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\"))
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        Ok(raw[1..raw.len() - 1].to_owned())
    } else if raw.is_empty() {
        Err("empty value".into())
    } else {
        Ok(raw.to_owned())
    }
}
