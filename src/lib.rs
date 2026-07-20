#![allow(unexpected_cfgs)]

use std::path::PathBuf;

pub mod build;
pub mod capture;
pub mod live;
pub mod llm;
pub mod mcp;
pub mod report;
pub mod storage;
pub mod tools;
pub mod verify;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CaptureResult {
    pub screenshot_png: Vec<u8>,
    pub dom_json: String,
    pub styles_json: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BaselineConfig {
    pub baseline_dir: PathBuf,
    pub retention_days: u32,
}

impl Default for BaselineConfig {
    fn default() -> Self {
        Self {
            baseline_dir: default_baseline_dir(),
            retention_days: 30,
        }
    }
}

pub fn default_baseline_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| std::env::temp_dir())
        .join("tauri-app-verify")
        .join("baselines")
}
