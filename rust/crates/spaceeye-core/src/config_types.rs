use serde::{Deserialize, Serialize};

/// Schema version matching `space-eye-satellite-config` 1.2.0.
pub const SATELLITE_CONFIG_VERSION: &str = "1.2.0";

/// How a satellite image should be scaled onto a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScalingOption {
    /// Show the whole image centered inside the display safe area.
    #[default]
    Fit,
    /// Fill the entire display, cropping overflow equally on both sides.
    Fill,
}

/// A single downloadable resolution/asset for a satellite view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSource {
    pub id: i64,
    pub url: String,
    #[serde(default)]
    pub estimated_size: Option<String>,
    pub update_interval: u64,
    pub dimensions: [u32; 2],
    #[serde(default)]
    pub is_thumbnail: bool,
    #[serde(default)]
    pub default_scaling: ScalingOption,
}

/// A named view provided by a satellite (e.g. Full Disk, Continental US).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SatelliteView {
    pub id: i64,
    pub name: String,
    pub image_sources: Vec<ImageSource>,
}

/// A weather satellite and its available views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Satellite {
    pub id: i64,
    pub name: String,
    pub views: Vec<SatelliteView>,
}

/// Root document fetched from the SpaceEye satellite config endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RootSatelliteConfig {
    pub satellites: Vec<Satellite>,
    #[serde(default)]
    pub dns_http_probe_override: Option<Vec<String>>,
}
