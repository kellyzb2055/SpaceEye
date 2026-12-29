use std::path::PathBuf;

use directories::ProjectDirs;

use crate::errors::{CoreError, Result};

/// Resolves application data and image cache directories.
///
/// Uses `%APPDATA%\space-eye` on Windows and XDG data dir on Linux.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub images_dir: PathBuf,
    pub config_file: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self> {
        let proj = ProjectDirs::from("com", "kydronepilot", "space-eye")
            .ok_or_else(|| CoreError::Config("Unable to determine app data directory".into()))?;
        let data_dir = proj.data_dir().to_path_buf();
        Ok(Self::from_data_dir(data_dir))
    }

    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        let images_dir = data_dir.join("images");
        let config_file = data_dir.join("config.json");
        Self {
            data_dir,
            images_dir,
            config_file,
        }
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.images_dir)?;
        Ok(())
    }
}
