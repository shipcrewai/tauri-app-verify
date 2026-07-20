use crate::CaptureResult;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, thiserror::Error)]
pub enum BaselineError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("missing baseline for {repo_key}/{checkpoint}. Capture one with `capture_baseline`.")]
    Missing {
        repo_key: String,
        checkpoint: String,
    },
    #[error("invalid baseline directory for {repo_key}/{checkpoint}: {message}")]
    Invalid {
        repo_key: String,
        checkpoint: String,
        message: String,
    },
}

fn sanitize_path_component(component: &str) -> String {
    component
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .collect()
}

pub fn baseline_path(repo_key: &str, checkpoint: &str, base_dir: &PathBuf) -> PathBuf {
    base_dir
        .join(sanitize_path_component(repo_key))
        .join(sanitize_path_component(checkpoint))
}

fn ensure_private_dir(path: &PathBuf) -> Result<(), BaselineError> {
    if !path.exists() {
        fs::create_dir_all(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(path)?.permissions();
            permissions.set_mode(0o700);
            fs::set_permissions(path, permissions)?;
        }
    }
    Ok(())
}

pub fn store_baseline(
    repo_key: &str,
    checkpoint: &str,
    capture: &CaptureResult,
    base_dir: &PathBuf,
) -> Result<PathBuf, BaselineError> {
    let path = baseline_path(repo_key, checkpoint, base_dir);
    ensure_private_dir(&path)?;

    fs::write(path.join("screenshot.png"), &capture.screenshot_png)?;
    fs::write(path.join("dom.json"), &capture.dom_json)?;
    fs::write(path.join("styles.json"), &capture.styles_json)?;

    Ok(path)
}

pub fn load_baseline(
    repo_key: &str,
    checkpoint: &str,
    base_dir: &PathBuf,
) -> Result<CaptureResult, BaselineError> {
    let path = baseline_path(repo_key, checkpoint, base_dir);

    let screenshot_png = path.join("screenshot.png");
    let dom_json_path = path.join("dom.json");
    let styles_json_path = path.join("styles.json");

    if !screenshot_png.exists() || !dom_json_path.exists() || !styles_json_path.exists() {
        return Err(BaselineError::Missing {
            repo_key: repo_key.to_string(),
            checkpoint: checkpoint.to_string(),
        });
    }

    let screenshot_png = fs::read(&screenshot_png)?;
    let dom_json = fs::read_to_string(&dom_json_path)?;
    let styles_json = fs::read_to_string(&styles_json_path)?;

    Ok(CaptureResult {
        screenshot_png,
        dom_json,
        styles_json,
    })
}

fn is_older_than_days(path: &PathBuf, retention_days: u64) -> io::Result<bool> {
    let metadata = fs::metadata(path)?;
    let mtime = metadata.modified()?;
    let now = SystemTime::now();
    let elapsed = now.duration_since(mtime).unwrap_or_default();
    Ok(elapsed.as_secs() > retention_days * 86400)
}

fn remove_dir_all_recursive(path: &PathBuf) -> io::Result<()> {
    fs::remove_dir_all(path)
}

pub fn prune_baselines(base_dir: &PathBuf, retention_days: u32) -> Result<usize, BaselineError> {
    let retention_days = retention_days as u64;
    let mut removed = 0usize;

    if !base_dir.exists() {
        return Ok(0);
    }

    for repo_entry in fs::read_dir(base_dir)? {
        let repo_entry = repo_entry?;
        let repo_path = repo_entry.path();
        if !repo_path.is_dir() {
            continue;
        }

        for checkpoint_entry in fs::read_dir(&repo_path)? {
            let checkpoint_entry = checkpoint_entry?;
            let checkpoint_path = checkpoint_entry.path();
            if !checkpoint_path.is_dir() {
                continue;
            }

            if is_older_than_days(&checkpoint_path, retention_days)? {
                remove_dir_all_recursive(&checkpoint_path)?;
                removed += 1;
            }
        }

        // Remove the repo directory if it is now empty.
        if repo_path.read_dir()?.next().is_none() {
            fs::remove_dir(&repo_path)?;
        }
    }

    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BaselineConfig;
    use crate::CaptureResult;
    use std::fs;

    fn temp_config() -> (tempfile::TempDir, BaselineConfig) {
        let dir = tempfile::tempdir().unwrap();
        let config = BaselineConfig {
            baseline_dir: dir.path().to_path_buf(),
            retention_days: 30,
        };
        (dir, config)
    }

    fn sample_capture() -> CaptureResult {
        CaptureResult {
            screenshot_png: vec![1, 2, 3, 4],
            dom_json: r#"{"selector":"body","children":[]}"#.to_string(),
            styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
        }
    }

    #[test]
    fn baseline_path_sanitizes_components() {
        let base = PathBuf::from("/tmp/baselines");
        let path = baseline_path("org/app:main", "check/point", &base);
        assert_eq!(
            path,
            PathBuf::from("/tmp/baselines/org_app_main/check_point")
        );
    }

    #[test]
    fn store_and_load_round_trip() {
        let (_dir, config) = temp_config();
        let capture = sample_capture();

        let stored = store_baseline("repo/one", "home", &capture, &config.baseline_dir).unwrap();
        assert!(stored.exists());
        assert!(stored.join("screenshot.png").exists());
        assert!(stored.join("dom.json").exists());
        assert!(stored.join("styles.json").exists());

        let loaded = load_baseline("repo/one", "home", &config.baseline_dir).unwrap();
        assert_eq!(loaded.screenshot_png, capture.screenshot_png);
        assert_eq!(loaded.dom_json, capture.dom_json);
        assert_eq!(loaded.styles_json, capture.styles_json);
    }

    #[test]
    fn load_missing_baseline_returns_instructions() {
        let (_dir, config) = temp_config();
        let err = load_baseline("unknown/repo", "missing", &config.baseline_dir)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Capture one with `capture_baseline`"));
    }

    #[test]
    fn baseline_dir_is_private() {
        let (_dir, config) = temp_config();
        let capture = sample_capture();
        let path = store_baseline("repo/private", "cp", &capture, &config.baseline_dir).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    #[test]
    fn prune_removes_old_baselines() {
        let (_dir, config) = temp_config();
        let capture = sample_capture();
        let path = store_baseline("repo/old", "cp", &capture, &config.baseline_dir).unwrap();

        // Backdate the checkpoint directory by modifying its mtime.
        let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1);
        filetime::set_file_mtime(&path, filetime::FileTime::from_system_time(old_time)).unwrap();

        let removed = prune_baselines(&config.baseline_dir, 1).unwrap();
        assert_eq!(removed, 1);
        assert!(!path.exists());
    }
}
