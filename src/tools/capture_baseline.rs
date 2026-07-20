use crate::storage::baseline;
use crate::{BaselineConfig, CaptureResult};
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CaptureBaselineError {
    #[error("baseline storage error: {0}")]
    Storage(#[from] baseline::BaselineError),
}

pub async fn capture_baseline(
    repo_key: String,
    checkpoint: String,
    capture: CaptureResult,
    config: &BaselineConfig,
) -> Result<PathBuf, CaptureBaselineError> {
    baseline::store_baseline(&repo_key,&checkpoint,
        &capture,
        &config.baseline_dir,
    )
    .map_err(CaptureBaselineError::Storage)
}

pub async fn load_baseline(
    repo_key: String,
    checkpoint: String,
    config: &BaselineConfig,
) -> Result<CaptureResult, CaptureBaselineError> {
    baseline::load_baseline(&repo_key,&checkpoint,
        &config.baseline_dir,
    )
    .map_err(CaptureBaselineError::Storage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CaptureResult;

    #[tokio::test]
    async fn capture_baseline_tool_stores_capture() {
        let dir = tempfile::tempdir().unwrap();
        let config = BaselineConfig {
            baseline_dir: dir.path().to_path_buf(),
            retention_days: 30,
        };
        let capture = CaptureResult {
            screenshot_png: vec![0, 1, 2, 3],
            dom_json: r#"{"selector":"body"}"#.to_string(),
            styles_json: r#"{"body":{}}"#.to_string(),
        };

        let path = capture_baseline(
            "repo".to_string(),
            "checkpoint".to_string(),
            capture.clone(),
            &config,
        )
        .await
        .unwrap();

        assert!(path.join("screenshot.png").exists());
        assert!(path.join("dom.json").exists());
        assert!(path.join("styles.json").exists());

        let loaded = load_baseline("repo".to_string(), "checkpoint".to_string(), &config)
            .await
            .unwrap();
        assert_eq!(loaded.screenshot_png, capture.screenshot_png);
    }

    #[tokio::test]
    async fn load_missing_baseline_returns_error_with_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let config = BaselineConfig {
            baseline_dir: dir.path().to_path_buf(),
            retention_days: 30,
        };

        let err = load_baseline("repo".to_string(), "checkpoint".to_string(), &config)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("Capture one with `capture_baseline`"));
    }
}
