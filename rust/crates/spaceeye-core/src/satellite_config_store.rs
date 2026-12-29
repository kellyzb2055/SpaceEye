use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::header::{ETAG, IF_NONE_MATCH};
use reqwest::{Client, StatusCode};

use crate::config_types::{
    ImageSource, RootSatelliteConfig, Satellite, SatelliteView, SATELLITE_CONFIG_VERSION,
};
use crate::errors::{CoreError, Result};
use crate::image_downloader::format_error_chain;

/// Seconds before refreshing the cached satellite config.
pub const INVALIDATION_TIMEOUT_SECS: u64 = 900;

const MAX_RETRIES: usize = 3;

/// Returns the S3 URL for the current schema version config.
pub fn satellite_config_url() -> String {
    format!(
        "https://spaceeye-satellite-configs.s3.us-east-2.amazonaws.com/{SATELLITE_CONFIG_VERSION}/config.json"
    )
}

/// Caching HTTP client for SpaceEye's remote satellite configuration.
#[derive(Debug, Default)]
pub struct SatelliteConfigStore {
    config: Option<RootSatelliteConfig>,
    etag: Option<String>,
    last_updated: Option<Instant>,
}

impl SatelliteConfigStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cached(&self) -> Option<&RootSatelliteConfig> {
        self.config.as_ref()
    }

    /// Loads a previously saved config JSON from disk as an offline fallback.
    pub fn load_disk_cache(&mut self, cache_path: &Path) -> Option<RootSatelliteConfig> {
        let content = std::fs::read_to_string(cache_path).ok()?;
        let parsed: RootSatelliteConfig = serde_json::from_str(&content).ok()?;
        self.config = Some(parsed.clone());
        Some(parsed)
    }

    /// Persists the fetched config JSON to disk for faster startup and offline resilience.
    pub fn save_disk_cache(&self, cache_path: &Path) {
        let Some(cfg) = &self.config else {
            return;
        };
        if let Some(parent) = cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(cfg) {
            let tmp = cache_path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, cache_path);
            }
        }
    }

    /// Returns the cached config if fresh, otherwise fetches using ETag revalidation.
    pub async fn get_config(&mut self, client: &Client) -> Result<&RootSatelliteConfig> {
        let is_fresh = self
            .last_updated
            .map(|t| t.elapsed() < Duration::from_secs(INVALIDATION_TIMEOUT_SECS))
            .unwrap_or(false);

        if self.config.is_none() || !is_fresh {
            self.refresh(client).await?;
        }
        self.config
            .as_ref()
            .ok_or_else(|| CoreError::Config("Satellite config missing after refresh".into()))
    }

    /// Fetches the remote satellite config with retry and detailed root-cause error reporting.
    pub async fn refresh(&mut self, client: &Client) -> Result<()> {
        let url = satellite_config_url();
        let mut last_err = String::new();

        for attempt in 0..MAX_RETRIES {
            if attempt > 0 {
                let delay = Duration::from_millis(600 * (attempt as u64));
                tokio::time::sleep(delay).await;
            }
            let mut req = client.get(&url);
            if let Some(etag) = &self.etag {
                req = req.header(IF_NONE_MATCH, etag.as_str());
            }
            match req.send().await {
                Ok(resp) => {
                    if resp.status() == StatusCode::NOT_MODIFIED && self.config.is_some() {
                        self.last_updated = Some(Instant::now());
                        return Ok(());
                    }
                    if !resp.status().is_success() {
                        last_err = format!("HTTP {} from satellite config server", resp.status());
                        continue;
                    }
                    let new_etag = resp
                        .headers()
                        .get(ETAG)
                        .and_then(|v| v.to_str().ok())
                        .map(ToOwned::to_owned);
                    match resp.json::<RootSatelliteConfig>().await {
                        Ok(parsed) => {
                            self.config = Some(parsed);
                            self.etag = new_etag;
                            self.last_updated = Some(Instant::now());
                            return Ok(());
                        }
                        Err(e) => {
                            last_err = format_error_chain(&e);
                        }
                    }
                }
                Err(e) => {
                    last_err = format_error_chain(&e);
                    tracing::warn!(
                        "Satellite config fetch attempt {}/{} failed: {}",
                        attempt + 1,
                        MAX_RETRIES,
                        last_err
                    );
                }
            }
        }

        Err(CoreError::Config(last_err))
    }

    pub fn find_view(&self, view_id: i64) -> Option<(&Satellite, &SatelliteView)> {
        let cfg = self.config.as_ref()?;
        for sat in &cfg.satellites {
            if let Some(view) = sat.views.iter().find(|v| v.id == view_id) {
                return Some((sat, view));
            }
        }
        None
    }

    pub fn find_thumbnail(view: &SatelliteView) -> Option<&ImageSource> {
        view.image_sources.iter().find(|s| s.is_thumbnail)
    }

    /// Selects the smallest non-thumbnail source exceeding the display's physical size,
    /// falling back to the largest available source.
    pub fn select_image_source(view: &SatelliteView, width: u32, height: u32) -> Option<&ImageSource> {
        let non_thumb: Vec<&ImageSource> = view
            .image_sources
            .iter()
            .filter(|s| !s.is_thumbnail)
            .collect();
        if non_thumb.is_empty() {
            return view.image_sources.last();
        }
        for src in &non_thumb {
            if src.dimensions[0] > width && src.dimensions[1] > height {
                return Some(*src);
            }
        }
        non_thumb.last().copied()
    }
}
