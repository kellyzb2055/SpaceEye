//! Pure Rust core library for SpaceEye (Windows 11 rewrite).
//!
//! Contains all platform-independent domain models, layout/crop math,
//! configuration persistence, satellite config caching, streaming image
//! downloads, and wallpaper composition.

pub mod app_config_store;
pub mod config_types;
pub mod custom_views;
pub mod default_view;
pub mod display_targets;
pub mod errors;
pub mod gallery;
pub mod image_downloader;
pub mod image_processor;
pub mod localization;
pub mod paths;
pub mod satellite_config_store;
pub mod wallpaper_layout;

pub use config_types::{
    ImageSource, RootSatelliteConfig, Satellite, SatelliteView, ScalingOption,
    SATELLITE_CONFIG_VERSION,
};
pub use errors::{CoreError, Result};
