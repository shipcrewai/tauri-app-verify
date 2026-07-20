//! Deterministic Tauri build detection and execution.
//!
//! The default driver uses the pinned Rust toolchain from `rust-toolchain.toml`, the
//! committed `Cargo.lock`, and the package-manager lockfile. All heavy steps are
//! hidden behind the [`BuildDriver`] trait so tests can inject mock drivers.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use thiserror::Error;
use tokio::process::Command;

/// Package manager detected from the repository root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    Npm,
    Yarn,
    Pnpm,
}

/// A detected Tauri project inside an isolated workspace.
#[derive(Debug, Clone)]
pub struct TauriProject {
    pub root: PathBuf,
    pub tauri_dir: PathBuf,
    pub cargo_toml: PathBuf,
    pub tauri_conf: PathBuf,
    pub cargo_lock: PathBuf,
    pub frontend_dir: PathBuf,
    pub package_manager: PackageManager,
    pub lockfile: PathBuf,
    pub toolchain: String,
}

/// Errors returned by the deterministic build pipeline.
#[derive(Debug, Error)]
pub enum BuildError {
    #[error("not a Tauri project: {0}")]
    NotTauriProject(String),
    #[error("missing Cargo.lock: {0}")]
    MissingCargoLock(PathBuf),
    #[error("missing package-manager lockfile: {0}")]
    MissingLockfile(PathBuf),
    #[error("toolchain install failed: {0}")]
    ToolchainInstall(String),
    #[error("frontend dependency install failed: {0}")]
    FrontendDeps(String),
    #[error("cargo build failed: {0}")]
    CargoBuild(String),
    #[error("binary not found in build output")]
    BinaryNotFound,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Driver that performs the actual build steps.
///
/// All methods are asynchronous and return a pinned future so the trait can be used
/// as a trait object without requiring `async-trait`.
pub trait BuildDriver: Send + Sync {
    fn install_toolchain<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<String, BuildError>> + Send + 'a>>;

    fn install_frontend_deps<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<(), BuildError>> + Send + 'a>>;

    fn cargo_build<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<PathBuf, BuildError>> + Send + 'a>>;
}

/// Detect a Tauri project layout in `root`.
///
/// Required files:
/// - `src-tauri/Cargo.toml`
/// - `src-tauri/tauri.conf.json`
/// - `src-tauri/Cargo.lock`
///
/// Also requires one of `package-lock.json`, `yarn.lock`, or `pnpm-lock.yaml`.
pub fn detect_tauri_project(root: &Path) -> Result<TauriProject, BuildError> {
    let tauri_dir = root.join("src-tauri");
    let cargo_toml = tauri_dir.join("Cargo.toml");
    let tauri_conf = tauri_dir.join("tauri.conf.json");
    let cargo_lock = tauri_dir.join("Cargo.lock");
    let frontend_dir = root.to_path_buf();

    if !tauri_dir.exists() || !cargo_toml.exists() || !tauri_conf.exists() {
        return Err(BuildError::NotTauriProject(format!(
            "expected {} and {}",
            cargo_toml.display(),
            tauri_conf.display()
        )));
    }

    if !cargo_lock.exists() {
        return Err(BuildError::MissingCargoLock(cargo_lock.clone()));
    }

    let (package_manager, lockfile) = detect_package_manager(root)?;
    let toolchain = read_toolchain(&tauri_dir).unwrap_or_else(default_toolchain);

    Ok(TauriProject {
        root: root.to_path_buf(),
        tauri_dir,
        cargo_toml,
        tauri_conf,
        cargo_lock,
        frontend_dir,
        package_manager,
        lockfile,
        toolchain,
    })
}

fn detect_package_manager(root: &Path) -> Result<(PackageManager, PathBuf), BuildError> {
    let candidates = [
        ("package-lock.json", PackageManager::Npm),
        ("yarn.lock", PackageManager::Yarn),
        ("pnpm-lock.yaml", PackageManager::Pnpm),
    ];
    for (file, pm) in candidates {
        let path = root.join(file);
        if path.exists() {
            return Ok((pm, path));
        }
    }
    Err(BuildError::MissingLockfile(root.join("package-lock.json")))
}

/// Read the pinned Rust channel from `src-tauri/rust-toolchain.toml`.
///
/// The file is expected to contain a `[toolchain]` section with a `channel` key.
/// If the file is missing or cannot be parsed, `None` is returned and the caller
/// should fall back to [`default_toolchain`].
pub fn read_toolchain(tauri_dir: &Path) -> Option<String> {
    let path = tauri_dir.join("rust-toolchain.toml");
    let content = std::fs::read_to_string(&path).ok()?;
    let mut in_toolchain = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("[toolchain]") {
            in_toolchain = true;
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_toolchain = false;
            continue;
        }
        if in_toolchain && trimmed.starts_with("channel") {
            let value = trimmed
                .split_once('=')?
                .1
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            return Some(value);
        }
    }
    None
}

/// Default toolchain when `rust-toolchain.toml` is absent.
///
/// Overridable via the `TAURI_APP_VERIFY_DEFAULT_TOOLCHAIN` environment variable.
pub fn default_toolchain() -> String {
    std::env::var("TAURI_APP_VERIFY_DEFAULT_TOOLCHAIN").unwrap_or_else(|_| "stable".to_string())
}

/// Production build driver that runs the real toolchain and package manager.
pub struct DefaultBuildDriver;

impl Default for DefaultBuildDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultBuildDriver {
    pub fn new() -> Self {
        Self
    }

    async fn run_command(cmd: &mut Command, ctx: &str) -> Result<(), BuildError> {
        let output = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(match ctx {
                "toolchain" => BuildError::ToolchainInstall(format!(
                    "command exited with {}: {}",
                    output.status, stderr
                )),
                "frontend" => BuildError::FrontendDeps(format!(
                    "command exited with {}: {}",
                    output.status, stderr
                )),
                "cargo" => BuildError::CargoBuild(format!(
                    "command exited with {}: {}",
                    output.status, stderr
                )),
                other => BuildError::CargoBuild(format!(
                    "{} command exited with {}: {}",
                    other, output.status, stderr
                )),
            });
        }
        Ok(())
    }
}

impl BuildDriver for DefaultBuildDriver {
    fn install_toolchain<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<String, BuildError>> + Send + 'a>> {
        Box::pin(async move {
            let mut cmd = Command::new("rustup");
            cmd.args(["toolchain", "install", &project.toolchain]);
            Self::run_command(&mut cmd, "toolchain").await?;
            Ok(project.toolchain.clone())
        })
    }

    fn install_frontend_deps<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<(), BuildError>> + Send + 'a>> {
        Box::pin(async move {
            let mut cmd = match project.package_manager {
                PackageManager::Npm => {
                    let mut c = Command::new("npm");
                    c.arg("ci");
                    c
                }
                PackageManager::Yarn => {
                    let mut c = Command::new("yarn");
                    c.args(["install", "--frozen-lockfile"]);
                    c
                }
                PackageManager::Pnpm => {
                    let mut c = Command::new("pnpm");
                    c.args(["install", "--frozen-lockfile"]);
                    c
                }
            };
            cmd.current_dir(&project.frontend_dir);
            Self::run_command(&mut cmd, "frontend").await
        })
    }

    fn cargo_build<'a>(
        &'a self,
        project: &'a TauriProject,
    ) -> Pin<Box<dyn Future<Output = Result<PathBuf, BuildError>> + Send + 'a>> {
        Box::pin(async move {
            let mut cmd = Command::new("cargo");
            cmd.args([
                format!("+{}", project.toolchain),
                "build".to_string(),
                "--release".to_string(),
                "--locked".to_string(),
                "--message-format=json".to_string(),
            ]);
            cmd.current_dir(&project.tauri_dir);
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::piped());

            let output = cmd.output().await?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(BuildError::CargoBuild(format!(
                    "cargo build exited with {}: {}",
                    output.status, stderr
                )));
            }

            parse_build_artifact(&output.stdout).ok_or(BuildError::BinaryNotFound)
        })
    }
}

fn parse_build_artifact(output: &[u8]) -> Option<PathBuf> {
    let text = String::from_utf8_lossy(output);
    for line in text.lines() {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        if value.get("reason")?.as_str()? == "compiler-artifact" {
            let filenames = value.get("filenames")?.as_array()?;
            if let Some(filename) = filenames.iter().next() {
                let path = filename.as_str()?;
                // Cargo reports the executable path as the first filename for a binary target.
                return Some(PathBuf::from(path));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_tauri_fixture(root: &Path) {
        let tauri_dir = root.join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::write(tauri_dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        std::fs::write(tauri_dir.join("tauri.conf.json"), "{}").unwrap();
        std::fs::write(tauri_dir.join("Cargo.lock"), "{}").unwrap();
        std::fs::write(root.join("package-lock.json"), "{}").unwrap();
    }

    #[test]
    fn detect_tauri_project_finds_required_files() {
        let root = tempfile::tempdir().unwrap();
        create_tauri_fixture(root.path());

        let project = detect_tauri_project(root.path()).unwrap();
        assert_eq!(project.root, root.path());
        assert!(project.cargo_toml.exists());
        assert!(project.tauri_conf.exists());
        assert_eq!(project.package_manager, PackageManager::Npm);
    }

    #[test]
    fn detect_tauri_project_requires_cargo_lock() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::write(tauri_dir.join("Cargo.toml"), "").unwrap();
        std::fs::write(tauri_dir.join("tauri.conf.json"), "").unwrap();
        std::fs::write(root.path().join("package-lock.json"), "").unwrap();

        let err = detect_tauri_project(root.path()).unwrap_err();
        assert!(err.to_string().contains("missing Cargo.lock"));
    }

    #[test]
    fn detect_tauri_project_requires_lockfile() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::write(tauri_dir.join("Cargo.toml"), "").unwrap();
        std::fs::write(tauri_dir.join("tauri.conf.json"), "").unwrap();
        std::fs::write(tauri_dir.join("Cargo.lock"), "").unwrap();

        let err = detect_tauri_project(root.path()).unwrap_err();
        assert!(err.to_string().contains("missing package-manager lockfile"));
    }

    #[test]
    fn read_toolchain_parses_channel() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::write(
            tauri_dir.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.70.0\"\n",
        )
        .unwrap();

        assert_eq!(read_toolchain(&tauri_dir).unwrap(), "1.70.0");
    }

    #[test]
    fn read_toolchain_uses_default_when_missing() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        assert_eq!(
            read_toolchain(&tauri_dir).unwrap_or_else(default_toolchain),
            "stable"
        );
    }

    #[test]
    fn parse_build_artifact_extracts_executable() {
        let lines = [
            r#"{"reason":"compiler-artifact","package_id":"app","target":{"name":"app","kind":["bin"]},"profile":"release","filenames":["/tmp/app"],"executable":"/tmp/app"}"#,
        ];
        let output = lines.join("\n");
        let path = parse_build_artifact(output.as_bytes()).unwrap();
        assert_eq!(path, PathBuf::from("/tmp/app"));
    }

    #[test]
    fn parse_build_artifact_returns_none_for_empty_output() {
        assert!(parse_build_artifact(b"").is_none());
    }

    use parking_lot::Mutex;

    struct MockBuildDriver {
        result: Mutex<Option<Result<PathBuf, BuildError>>>,
    }

    impl Default for MockBuildDriver {
        fn default() -> Self {
            Self {
                result: Mutex::new(Some(Ok(PathBuf::new()))),
            }
        }
    }

    impl BuildDriver for MockBuildDriver {
        fn install_toolchain<'a>(
            &'a self,
            _project: &'a TauriProject,
        ) -> Pin<Box<dyn Future<Output = Result<String, BuildError>> + Send + 'a>> {
            Box::pin(async move { Ok("stable".to_string()) })
        }

        fn install_frontend_deps<'a>(
            &'a self,
            _project: &'a TauriProject,
        ) -> Pin<Box<dyn Future<Output = Result<(), BuildError>> + Send + 'a>> {
            Box::pin(async move { Ok(()) })
        }

        fn cargo_build<'a>(
            &'a self,
            _project: &'a TauriProject,
        ) -> Pin<Box<dyn Future<Output = Result<PathBuf, BuildError>> + Send + 'a>> {
            let result = self.result.lock().take().expect("mock result set");
            Box::pin(async move { result })
        }
    }

    #[tokio::test]
    async fn mock_build_driver_can_fail_and_report_error() {
        let root = tempfile::tempdir().unwrap();
        create_tauri_fixture(root.path());
        let project = detect_tauri_project(root.path()).unwrap();

        let driver = MockBuildDriver {
            result: Mutex::new(Some(Err(BuildError::CargoBuild(
                "mock failure".to_string(),
            )))),
        };

        let err = driver.cargo_build(&project).await.unwrap_err();
        assert!(err.to_string().contains("mock failure"));
    }
}
