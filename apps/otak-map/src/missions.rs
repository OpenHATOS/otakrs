//! Data package (`.zip`) import/export and mission subscription feed state.

use otak_cot::{Event, Feature};
use otak_datapkg::DataPackage;
use std::path::Path;
use uuid::Uuid;

/// A single item synchronized under a mission feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionItem {
    pub uid: String,
    pub label: String,
}

/// Summary and subscription state for one TAK mission feed.
#[derive(Debug, Clone)]
pub struct MissionSummary {
    pub name: String,
    pub subscribed: bool,
    pub items: Vec<MissionItem>,
}

/// Manages local Data Packages and TAK mission subscriptions.
#[derive(Debug, Clone)]
pub struct MissionManager {
    pub missions: Vec<MissionSummary>,
    pub imported_packages: Vec<String>,
}

impl Default for MissionManager {
    fn default() -> Self {
        Self {
            missions: vec![MissionSummary {
                name: "public".to_owned(),
                subscribed: true,
                items: Vec::new(),
            }],
            imported_packages: Vec::new(),
        }
    }
}

impl MissionManager {
    /// Add a mission feed if not already present, and mark it subscribed.
    pub fn subscribe(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(existing) = self.missions.iter_mut().find(|m| m.name == trimmed) {
            existing.subscribed = true;
        } else {
            self.missions.push(MissionSummary {
                name: trimmed.to_owned(),
                subscribed: true,
                items: Vec::new(),
            });
        }
    }

    /// Toggle subscription state of mission at `index`.
    pub fn toggle_mission(&mut self, index: usize) {
        if let Some(mission) = self.missions.get_mut(index) {
            mission.subscribed = !mission.subscribed;
        }
    }

    /// Parse a TAK `.zip` Data Package from `bytes`, returning `(package_name, features)`.
    pub fn import_datapkg_bytes(&mut self, bytes: &[u8]) -> Result<(String, Vec<Feature>), String> {
        let pkg = DataPackage::read_zip(bytes).map_err(|e| format!("invalid data package: {e}"))?;
        let mut features = Vec::new();
        for (entry_path, payload) in &pkg.files {
            let is_cot = Path::new(entry_path).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("cot") || ext.eq_ignore_ascii_case("xml")
            });
            if !is_cot {
                continue;
            }
            if let Ok(xml) = std::str::from_utf8(payload)
                && let Some(feature) = Feature::from_xml(xml)
            {
                features.push(feature);
            }
        }
        let pkg_name = if pkg.manifest.name.is_empty() {
            "DataPackage".to_owned()
        } else {
            pkg.manifest.name
        };
        self.imported_packages.push(pkg_name.clone());
        Ok((pkg_name, features))
    }

    /// Import a TAK `.zip` Data Package from disk.
    pub fn import_datapkg_file(&mut self, path: &Path) -> Result<(String, Vec<Feature>), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("read failed: {e}"))?;
        self.import_datapkg_bytes(&bytes)
    }
}

/// Export `features` into a TAK-compatible `.zip` Data Package byte buffer.
pub fn export_features_datapkg(name: &str, features: &[Feature]) -> Result<Vec<u8>, String> {
    let now = jiff::Timestamp::now();
    let mut events = Vec::with_capacity(features.len());
    for feat in features {
        let xml = feat.to_xml(now);
        if let Ok(ev) = Event::from_xml(&xml) {
            events.push(ev);
        }
    }
    let pkg_uid = Uuid::new_v4().to_string();
    crate::tactical::export_markers_datapkg(&pkg_uid, name, &events)
        .map_err(|e| format!("data package export failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use otak_cot::Pin;

    #[test]
    fn exports_and_reimports_features_in_tak_datapkg() {
        let features = vec![Feature::Pin(Pin {
            uid: Uuid::new_v4(),
            lat: 38.8977,
            lon: -77.0365,
        })];
        let zip = export_features_datapkg("Mission Alpha", &features).expect("zip bytes");
        let mut mgr = MissionManager::default();
        let (name, parsed) = mgr.import_datapkg_bytes(&zip).expect("import zip");
        assert_eq!(name, "Mission Alpha");
        assert_eq!(parsed.len(), 1);
        assert_eq!(mgr.imported_packages, ["Mission Alpha"]);
    }

    #[test]
    fn manages_mission_subscriptions() {
        let mut mgr = MissionManager::default();
        assert_eq!(mgr.missions.len(), 1);
        mgr.subscribe("sar-sector-4");
        assert_eq!(mgr.missions.len(), 2);
        assert!(mgr.missions[1].subscribed);
        mgr.toggle_mission(1);
        assert!(!mgr.missions[1].subscribed);
    }
}
