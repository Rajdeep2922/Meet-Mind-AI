use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::AppResult;

#[derive(Debug, Clone)]
pub struct StoragePaths {
    pub data_root: PathBuf,
    pub db_path: PathBuf,
    pub recordings_dir: PathBuf,
    pub models_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageSummary {
    pub storage_drive_label: String,
    pub db_size_bytes: u64,
    pub db_initialized: bool,
    pub recordings_count: usize,
    pub models_count: usize,
}

impl StoragePaths {
    pub fn initialize(data_root: PathBuf) -> AppResult<Self> {
        let recordings_dir = data_root.join("recordings");
        let models_dir = data_root.join("models");
        let db_path = data_root.join("meetmind.db");

        fs::create_dir_all(&data_root)?;
        fs::create_dir_all(&recordings_dir)?;
        fs::create_dir_all(&models_dir)?;

        Ok(Self {
            data_root,
            db_path,
            recordings_dir,
            models_dir,
        })
    }

    pub fn summary(&self) -> StorageSummary {
        let db_size_bytes = fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let db_initialized = self.db_path.exists();
        let recordings_count = count_entries(&self.recordings_dir);
        let models_count = count_entries(&self.models_dir);

        StorageSummary {
            storage_drive_label: drive_label_for_path(&self.data_root),
            db_size_bytes,
            db_initialized,
            recordings_count,
            models_count,
        }
    }
}

fn count_entries(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0)
}

fn drive_label_for_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some((prefix, _)) = raw.split_once(':') {
        if prefix.len() == 1 {
            return format!("{}:\\", prefix.to_uppercase());
        }
    }
    "Local App Data".to_string()
}
