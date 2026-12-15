//! Basemap source registry, tile URL templates, cache namespacing, and opacity control.

use serde::{Deserialize, Serialize};

/// A raster XYZ tile basemap source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasemapSource {
    /// Stable cache-namespace identifier (ASCII slug).
    pub id: String,
    /// Human-readable label shown in the toolbar.
    pub name: String,
    /// URL template supporting `{z}`, `{x}`, and `{y}` placeholders.
    pub url_template: String,
    /// Attribution text displayed in the map footer.
    pub attribution: String,
    /// Maximum supported zoom level.
    pub max_zoom: u8,
}

impl BasemapSource {
    /// Expand `{z}`, `{x}`, and `{y}` placeholders for a tile coordinate.
    #[must_use]
    pub fn tile_url(&self, z: u8, x: i32, y: i32) -> String {
        self.url_template
            .replace("{z}", &z.to_string())
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string())
    }

    /// Cache filename scoped to this basemap's namespace.
    #[must_use]
    pub fn cache_filename(&self, z: u8, x: i32, y: i32) -> String {
        format!("{}-{z}-{x}-{y}.tile", self.id)
    }
}

/// Manages available basemap sources, active selection, and display opacity.
#[derive(Debug, Clone)]
pub struct BasemapManager {
    pub sources: Vec<BasemapSource>,
    pub active_index: usize,
    pub opacity: f32,
}

impl Default for BasemapManager {
    fn default() -> Self {
        Self {
            sources: vec![
                BasemapSource {
                    id: "osm".to_owned(),
                    name: "OSM".to_owned(),
                    url_template: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".to_owned(),
                    attribution: "© OpenStreetMap contributors".to_owned(),
                    max_zoom: 19,
                },
                BasemapSource {
                    id: "topo".to_owned(),
                    name: "Topo".to_owned(),
                    url_template: "https://tile.opentopomap.org/{z}/{x}/{y}.png".to_owned(),
                    attribution: "© OpenTopoMap (CC-BY-SA)".to_owned(),
                    max_zoom: 17,
                },
                BasemapSource {
                    id: "satellite".to_owned(),
                    name: "Satellite".to_owned(),
                    url_template: "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}".to_owned(),
                    attribution: "Tiles © Esri".to_owned(),
                    max_zoom: 19,
                },
                BasemapSource {
                    id: "dark".to_owned(),
                    name: "Dark".to_owned(),
                    url_template: "https://a.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png"
                        .to_owned(),
                    attribution: "© CARTO · © OpenStreetMap".to_owned(),
                    max_zoom: 19,
                },
            ],
            active_index: 0,
            opacity: 1.0,
        }
    }
}

impl BasemapManager {
    /// Currently active basemap source.
    #[must_use]
    pub fn active(&self) -> &BasemapSource {
        &self.sources[self.active_index.min(self.sources.len().saturating_sub(1))]
    }

    /// Cycle to the next basemap source.
    pub fn cycle(&mut self) {
        if !self.sources.is_empty() {
            self.active_index = (self.active_index + 1) % self.sources.len();
        }
    }

    /// Step basemap opacity through 100% -> 75% -> 50% -> 25% -> 100%.
    pub fn cycle_opacity(&mut self) {
        self.opacity = if self.opacity > 0.85 {
            0.75
        } else if self.opacity > 0.60 {
            0.50
        } else if self.opacity > 0.35 {
            0.25
        } else {
            1.0
        };
    }

    /// Register a custom XYZ basemap source. Returns `false` if template lacks placeholders.
    #[allow(dead_code)]
    pub fn add_custom(&mut self, name: impl Into<String>, url_template: impl Into<String>) -> bool {
        let template = url_template.into();
        if !template.contains("{z}") || !template.contains("{x}") || !template.contains("{y}") {
            return false;
        }
        let name = name.into();
        let slug: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let id = if slug.is_empty() {
            format!("custom{}", self.sources.len())
        } else {
            slug
        };
        self.sources.push(BasemapSource {
            id,
            name,
            url_template: template,
            attribution: "Custom tile source".to_owned(),
            max_zoom: 19,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_xyz_and_zyx_templates_and_namespaces_cache() {
        let mgr = BasemapManager::default();
        assert_eq!(
            mgr.sources[0].tile_url(12, 1205, 1539),
            "https://tile.openstreetmap.org/12/1205/1539.png"
        );
        assert_eq!(
            mgr.sources[2].tile_url(12, 1205, 1539),
            "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/12/1539/1205"
        );
        assert_ne!(
            mgr.sources[0].cache_filename(12, 1205, 1539),
            mgr.sources[2].cache_filename(12, 1205, 1539)
        );
    }

    #[test]
    fn cycles_basemaps_and_opacity_and_validates_custom_sources() {
        let mut mgr = BasemapManager::default();
        assert_eq!(mgr.active().id, "osm");
        mgr.cycle();
        assert_eq!(mgr.active().id, "topo");
        mgr.cycle_opacity();
        assert!((mgr.opacity - 0.75).abs() < 1e-6);
        assert!(!mgr.add_custom("Bad", "https://example.com/static.png"));
        assert!(mgr.add_custom("Local MBTiles", "http://127.0.0.1:8080/{z}/{x}/{y}.png"));
        assert_eq!(mgr.sources.last().unwrap().id, "localmbtiles");
    }
}
