//! Desktop connection profiles, connection-package import, trust diagnostics, and active channel filtering.

use otak_datapkg::DataPackage;
use otak_net::{ConnectionConfig, Identity, TlsConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One saved TAK server connection profile.
///
/// Passphrases and passwords are never persisted to disk (`#[serde(skip)]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub name: String,
    pub address: String,
    pub use_tls: bool,
    pub server_name: Option<String>,
    pub ca_path: Option<String>,
    pub cert_path: Option<String>,
    pub key_path: Option<String>,
    pub p12_path: Option<String>,
    pub active_channels: BTreeSet<String>,
    /// Transient in-memory passphrase for PKCS#12 unlocking; never serialized to disk.
    #[serde(skip)]
    pub transient_passphrase: Option<String>,
}

impl Default for ConnectionProfile {
    fn default() -> Self {
        let mut active_channels = BTreeSet::new();
        active_channels.insert("__ANON__".into());
        Self {
            name: "Local TAK".into(),
            address: "127.0.0.1:8089".into(),
            use_tls: true,
            server_name: None,
            ca_path: None,
            cert_path: None,
            key_path: None,
            p12_path: None,
            active_channels,
            transient_passphrase: None,
        }
    }
}

impl ConnectionProfile {
    /// Convert this profile into an [`otak_net::ConnectionConfig`].
    #[must_use]
    pub fn to_connection_config(&self) -> ConnectionConfig {
        let tls = self.use_tls.then(|| {
            let identity = if let Some(p12) = &self.p12_path {
                Some(Identity::Pkcs12 {
                    path: PathBuf::from(p12),
                    passphrase: self.transient_passphrase.clone().unwrap_or_default(),
                })
            } else if let (Some(cert), Some(key)) = (&self.cert_path, &self.key_path) {
                Some(Identity::Pem {
                    cert_chain: PathBuf::from(cert),
                    key: PathBuf::from(key),
                })
            } else {
                None
            };
            TlsConfig {
                server_name: self.server_name.clone(),
                ca: self.ca_path.as_ref().map(PathBuf::from),
                identity,
            }
        });
        ConnectionConfig {
            address: self.address.clone(),
            tls,
        }
    }
}

/// Live connection status displayed in the desktop Connection Manager.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConnectionStatus {
    #[default]
    Disconnected,
    Connected,
    Failed(String),
}

/// Manages multiple saved server profiles, active channels, and trust diagnostics.
#[derive(Debug, Clone)]
pub struct ConnectionManager {
    pub profiles: Vec<ConnectionProfile>,
    pub active_index: usize,
    pub status: ConnectionStatus,
    pub known_channels: BTreeSet<String>,
}

impl Default for ConnectionManager {
    fn default() -> Self {
        let mut known_channels = BTreeSet::new();
        for ch in ["__ANON__", "Cyan", "Yellow", "Green", "Red"] {
            known_channels.insert(ch.into());
        }
        Self {
            profiles: vec![ConnectionProfile::default()],
            active_index: 0,
            status: ConnectionStatus::Disconnected,
            known_channels,
        }
    }
}

impl ConnectionManager {
    /// Currently selected profile.
    #[must_use]
    pub fn active(&self) -> &ConnectionProfile {
        &self.profiles[self.active_index]
    }

    /// Mutably access the currently selected profile.
    pub fn active_mut(&mut self) -> &mut ConnectionProfile {
        &mut self.profiles[self.active_index]
    }

    /// Add a new profile and select it.
    pub fn add_profile(&mut self, profile: ConnectionProfile) {
        for ch in &profile.active_channels {
            self.known_channels.insert(ch.clone());
        }
        self.profiles.push(profile);
        self.active_index = self.profiles.len() - 1;
    }

    /// Switch to saved profile `index` if valid.
    pub fn select_profile(&mut self, index: usize) {
        if index < self.profiles.len() {
            self.active_index = index;
            self.status = ConnectionStatus::Disconnected;
        }
    }

    /// Toggle whether `channel` is active on the current profile.
    pub fn toggle_channel(&mut self, channel: &str) {
        self.known_channels.insert(channel.to_owned());
        let active = &mut self.profiles[self.active_index].active_channels;
        if !active.remove(channel) {
            active.insert(channel.to_owned());
        }
    }

    /// Returns true if an event belonging to `group` should be shown/sent under the active channel selection.
    #[must_use]
    pub fn accepts_group(&self, group: Option<&str>) -> bool {
        let active = &self.active().active_channels;
        if active.is_empty() {
            return true;
        }
        let name = group.unwrap_or("__ANON__");
        active.contains(name)
    }

    /// Persist saved profiles to `path` as JSON (excluding all transient secrets).
    ///
    /// # Errors
    /// Returns an error string on serialization or I/O failure.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&self.profiles).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    /// Load saved profiles from `path`, falling back to default if the file does not exist.
    ///
    /// # Errors
    /// Returns an error string if the file exists but cannot be parsed.
    pub fn load_from(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let profiles: Vec<ConnectionProfile> =
            serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        if profiles.is_empty() {
            return Ok(Self::default());
        }
        let mut mgr = Self {
            profiles,
            ..Self::default()
        };
        for p in &mgr.profiles {
            for ch in &p.active_channels {
                mgr.known_channels.insert(ch.clone());
            }
        }
        Ok(mgr)
    }

    /// Import a TAK `.zip` connection package and add its server profile.
    ///
    /// # Errors
    /// Returns an error string if the zip or `.pref` entry cannot be parsed.
    pub fn import_connection_package(
        &mut self,
        zip_bytes: &[u8],
    ) -> Result<&ConnectionProfile, String> {
        let pkg = DataPackage::read_zip(zip_bytes).map_err(|e| e.to_string())?;
        let pref_xml = pkg
            .files
            .iter()
            .find(|(name, _)| {
                Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pref"))
            })
            .and_then(|(_, bytes)| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| "connection package contains no .pref file".to_owned())?;

        let connect_str = extract_pref_entry(pref_xml, "connectString0")
            .ok_or_else(|| "missing connectString0 in .pref".to_owned())?;
        let parts: Vec<&str> = connect_str.split(':').collect();
        if parts.len() < 2 {
            return Err(format!("invalid connectString0 `{connect_str}`"));
        }
        let host = parts[0];
        let port = parts[1];
        let use_tls = parts.get(2).copied().unwrap_or("ssl") != "tcp";
        let description = extract_pref_entry(pref_xml, "description0")
            .unwrap_or_else(|| pkg.manifest.name.clone());

        let mut profile = ConnectionProfile {
            name: description,
            address: format!("{host}:{port}"),
            use_tls,
            server_name: Some(host.to_owned()),
            ..ConnectionProfile::default()
        };
        profile.active_channels.insert("__ANON__".into());
        self.add_profile(profile);
        Ok(self.active())
    }
}

/// Classify a TLS/auth/transport error message into a clear operator-facing diagnosis.
#[must_use]
pub fn diagnose_trust_error(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("expired") || lower.contains("not valid yet") {
        "Certificate expired or not yet valid — re-enroll client certificate"
    } else if lower.contains("unknownissuer")
        || lower.contains("unknown ca")
        || lower.contains("certificate verify failed")
        || lower.contains("invalid peer certificate")
    {
        "Untrusted server CA — import the server truststore (.p12 / CA PEM)"
    } else if lower.contains("passphrase")
        || lower.contains("mac verify")
        || lower.contains("pkcs12")
    {
        "Invalid PKCS#12 passphrase or corrupted client keystore"
    } else if lower.contains("401") || lower.contains("unauthorized") {
        "Authentication rejected — check username, password, or token"
    } else if lower.contains("connection refused") || lower.contains("timed out") {
        "Server unreachable — verify host, port, and firewall rules"
    } else {
        "Connection failed — inspect TLS identity and server logs"
    }
}

fn extract_pref_entry(xml: &str, key: &str) -> Option<String> {
    let needle = format!("key=\"{key}\"");
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let gt = rest.find('>')?;
    let after_gt = &rest[gt + 1..];
    let end = after_gt.find("</entry>")?;
    Some(after_gt[..end].trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use otak_datapkg::{ConnectionPref, ContentEntry, Manifest};
    use tempfile::TempDir;

    #[test]
    fn persists_profiles_without_plaintext_passphrase() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("profiles.json");

        let mut mgr = ConnectionManager::default();
        mgr.active_mut().name = "Ops Server".into();
        mgr.active_mut().address = "tak.ops.example:8089".into();
        mgr.active_mut().p12_path = Some("/tmp/alice.p12".into());
        mgr.active_mut().transient_passphrase = Some("super-secret-pass".into());
        mgr.toggle_channel("Cyan");
        mgr.save_to(&path).expect("save");

        let raw = std::fs::read_to_string(&path).expect("read");
        assert!(
            !raw.contains("super-secret-pass"),
            "passphrase must never be persisted to disk"
        );

        let loaded = ConnectionManager::load_from(&path).expect("load");
        assert_eq!(loaded.active().name, "Ops Server");
        assert_eq!(loaded.active().address, "tak.ops.example:8089");
        assert_eq!(loaded.active().transient_passphrase, None);
        assert!(loaded.accepts_group(Some("Cyan")));
        assert!(!loaded.accepts_group(Some("Red")));
    }

    #[test]
    fn imports_connection_package_and_diagnoses_trust_errors() {
        let pref = ConnectionPref {
            description: "Field TAK".into(),
            connect_string: "field.tak.example:8089:ssl".into(),
            ca_location: Some("certs/truststore.p12".into()),
            ca_password: Some("atakatak".into()),
            client_cert_location: None,
            client_cert_password: None,
            enroll_for_cert: true,
        };
        let pkg = DataPackage {
            manifest: Manifest {
                uid: "pkg-connect".into(),
                name: "Field TAK".into(),
                on_receive_delete: true,
                contents: vec![ContentEntry {
                    zip_entry: "certs/server.pref".into(),
                    ignore: false,
                }],
            },
            files: vec![("certs/server.pref".into(), pref.to_xml().into_bytes())],
        };
        let zip = pkg.write_zip().expect("zip");

        let mut mgr = ConnectionManager::default();
        let imported = mgr.import_connection_package(&zip).expect("import");
        assert_eq!(imported.name, "Field TAK");
        assert_eq!(imported.address, "field.tak.example:8089");
        assert!(imported.use_tls);

        assert!(diagnose_trust_error("certificate expired").contains("expired"));
        assert!(diagnose_trust_error("UnknownIssuer").contains("Untrusted"));
        assert!(diagnose_trust_error("invalid PKCS12 passphrase").contains("passphrase"));
        assert!(diagnose_trust_error("connection refused").contains("unreachable"));
    }
}
