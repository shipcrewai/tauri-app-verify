//! Isolated workspace preparation for deterministic Mode A builds.
//!
//! An [`IsolatedWorkspace`] clones or copies a target repository into a fresh
//! temporary directory and removes it when dropped, unless the caller explicitly
//! persists it for debugging.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use thiserror::Error;
use tokio::process::Command;

/// Errors that can occur while preparing an isolated workspace.
#[derive(Debug, Error)]
pub enum IsolateError {
    #[error("source not found: {0}")]
    SourceNotFound(PathBuf),
    #[error("git clone failed: {0}")]
    GitClone(String),
    #[error("copy failed: {0}")]
    Copy(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// A temporary workspace containing a copy of the target repository.
///
/// The directory is deleted when this value is dropped unless [`IsolatedWorkspace::keep`]
/// is called. This guarantees cleanup even if the build or verification panics.
#[derive(Debug)]
pub struct IsolatedWorkspace {
    temp: Option<tempfile::TempDir>,
}

impl IsolatedWorkspace {
    /// Prepare an isolated workspace from `source`.
    ///
    /// `source` may be:
    /// - an `http://`, `https://`, or `git@` URL (cloned with `git`)
    /// - an absolute or relative path to a local directory (copied recursively)
    pub async fn prepare(source: &str) -> Result<Self, IsolateError> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().to_path_buf();

        if looks_like_git_url(source) {
            git_clone(source, &root).await?;
        } else {
            let src = Path::new(source);
            if !src.exists() {
                return Err(IsolateError::SourceNotFound(src.to_path_buf()));
            }
            if !src.is_dir() {
                return Err(IsolateError::Copy(format!(
                    "{} is not a directory",
                    src.display()
                )));
            }
            copy_dir(src, &root).await?;
        }

        Ok(Self { temp: Some(temp) })
    }

    /// Return the root path of the isolated workspace.
    pub fn path(&self) -> &Path {
        self.temp.as_ref().expect("workspace is kept").path()
    }

    /// Persist the workspace by moving it out of the temp directory and returning its path.
    ///
    /// After calling this, the directory is no longer automatically cleaned up.
    #[allow(deprecated)]
    pub fn keep(mut self) -> PathBuf {
        let temp = self.temp.take().expect("workspace already kept");
        temp.into_path()
    }
}

impl Drop for IsolatedWorkspace {
    fn drop(&mut self) {
        // Dropping the TempDir cleans up the directory. If `keep()` was called, the
        // TempDir is already taken and there is nothing to clean up.
        if let Some(temp) = self.temp.take() {
            drop(temp);
        }
    }
}

fn looks_like_git_url(source: &str) -> bool {
    source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("git@")
        || source.ends_with(".git")
}

async fn git_clone(url: &str, dest: &Path) -> Result<(), IsolateError> {
    let output = Command::new("git")
        .args(["clone", "--depth", "1", url])
        .arg(dest)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(IsolateError::GitClone(format!(
            "git clone exited with {}: {}",
            output.status, stderr
        )));
    }
    Ok(())
}

async fn copy_dir(src: &Path, dst: &Path) -> Result<(), IsolateError> {
    tokio::fs::create_dir_all(dst).await?;
    let mut entries = tokio::fs::read_dir(src).await?;
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let name = match path.file_name() {
            Some(name) => name,
            None => continue,
        };
        let target = dst.join(name);
        if path.is_dir() {
            Box::pin(copy_dir(&path, &target)).await?;
        } else {
            tokio::fs::copy(&path, &target).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prepare_creates_temp_workspace_from_local_dir() {
        let src = tempfile::tempdir().unwrap();
        tokio::fs::write(src.path().join("file.txt"), b"hello")
            .await
            .unwrap();
        tokio::fs::create_dir_all(src.path().join("nested"))
            .await
            .unwrap();
        tokio::fs::write(src.path().join("nested/inner.txt"), b"world")
            .await
            .unwrap();

        let workspace = IsolatedWorkspace::prepare(src.path().to_str().unwrap())
            .await
            .unwrap();
        assert!(workspace.path().join("file.txt").exists());
        assert!(workspace.path().join("nested/inner.txt").exists());
    }

    #[tokio::test]
    async fn workspace_is_cleaned_up_on_drop() {
        let src = tempfile::tempdir().unwrap();
        tokio::fs::write(src.path().join("file.txt"), b"hello")
            .await
            .unwrap();

        let path = {
            let workspace = IsolatedWorkspace::prepare(src.path().to_str().unwrap())
                .await
                .unwrap();
            workspace.path().to_path_buf()
        };

        assert!(!path.exists(), "workspace should be cleaned up after drop");
    }

    #[tokio::test]
    async fn keep_prevents_cleanup() {
        let src = tempfile::tempdir().unwrap();
        tokio::fs::write(src.path().join("file.txt"), b"hello")
            .await
            .unwrap();

        let workspace = IsolatedWorkspace::prepare(src.path().to_str().unwrap())
            .await
            .unwrap();
        let path = workspace.path().to_path_buf();
        let kept = workspace.keep();
        assert_eq!(kept, path);
        assert!(kept.exists(), "kept workspace should still exist");

        // Cleanup manually so the test doesn't leave behind temp files.
        tokio::fs::remove_dir_all(&kept).await.unwrap();
    }

    #[tokio::test]
    async fn missing_source_returns_error() {
        let err = IsolatedWorkspace::prepare("/definitely/not/a/real/path")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("source not found"));
    }
}
