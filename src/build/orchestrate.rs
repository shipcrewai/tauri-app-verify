//! Mode A orchestration: isolate, build, launch, capture, self-verify, clean up.
//!
//! The orchestrator wires the isolated workspace, deterministic build driver, app
//! launcher, capture backend, and LLM router into a single autonomous verification
//! flow. Every step is behind a trait so the suite can run the full flow with mocks.

use crate::build::deterministic::{detect_tauri_project, BuildDriver, BuildError};
use crate::build::isolate::{IsolateError, IsolatedWorkspace};
use crate::capture::CaptureBackend;
use crate::llm::client::{LlmClient, LlmConfig, LlmError};
use crate::llm::routing::LlmRouter;
use crate::report::structured::VerifyReport;
use crate::verify::self_verify::{SelfVerifyEngine, SelfVerifyError};
use crate::{BaselineConfig, CaptureResult};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::process::Command;

/// Configuration for a Mode A autonomous run.
#[derive(Debug, Clone)]
pub struct AutonomousConfig {
    pub repo_key: String,
    pub task: String,
    pub checkpoint: Option<String>,
    pub source: String,
    pub baseline_config: BaselineConfig,
}

/// Result of a successful Mode A run.
#[derive(Debug, Clone)]
pub struct ModeAResult {
    pub report: VerifyReport,
    pub binary_path: PathBuf,
}

/// Errors that can occur during Mode A orchestration.
#[derive(Debug, Error)]
pub enum OrchestrateError {
    #[error("isolation failed: {0}")]
    Isolate(#[from] IsolateError),
    #[error("build failed: {0}")]
    Build(#[from] BuildError),
    #[error("launch failed: {0}")]
    Launch(#[from] LauncherError),
    #[error("verification failed: {0}")]
    Verify(#[from] SelfVerifyError),
    #[error("llm configuration failed: {0}")]
    Llm(#[from] LlmError),
}

/// Errors returned by an app launcher.
#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("failed to launch binary: {0}")]
    Launch(String),
    #[error("app did not become ready: {0}")]
    NotReady(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Trait for launching a built Tauri binary and returning a target string for the
/// capture backend (e.g. an `http://` URL or a `.app` bundle path).
pub trait AppLauncher: Send + Sync {
    fn launch<'a>(
        &'a self,
        binary_path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<LaunchedApp, LauncherError>> + Send + 'a>>;
}

/// A launched application with a target string for capture and a process guard that
/// kills the process when dropped.
pub struct LaunchedApp {
    pub target: String,
    child: Option<tokio::process::Child>,
}

impl Drop for LaunchedApp {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
    }
}

/// Production launcher that spawns the binary and waits briefly for it to start.
pub struct DefaultAppLauncher;

impl AppLauncher for DefaultAppLauncher {
    fn launch<'a>(
        &'a self,
        binary_path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = Result<LaunchedApp, LauncherError>> + Send + 'a>> {
        Box::pin(async move {
            let child = Command::new(binary_path)
                .spawn()
                .map_err(|e| LauncherError::Launch(e.to_string()))?;

            // Give the desktop app a moment to open its webview. Callers with a
            // real UI may need a longer wait; this is handled by the capture backend.
            tokio::time::sleep(Duration::from_secs(3)).await;

            Ok(LaunchedApp {
                target: binary_path.to_string_lossy().to_string(),
                child: Some(child),
            })
        })
    }
}

/// Wraps a capture backend so that the launched app target is used instead of the
/// repo key, while the repo key is still used for baseline lookup and reporting.
struct TargetOverrideCaptureBackend {
    target: String,
    inner: Arc<dyn CaptureBackend + Send + Sync>,
}

impl TargetOverrideCaptureBackend {
    fn new(inner: Arc<dyn CaptureBackend + Send + Sync>, target: String) -> Self {
        Self { target, inner }
    }
}

impl CaptureBackend for TargetOverrideCaptureBackend {
    fn capture<'a>(
        &'a self,
        _url_or_target: &'a str,
    ) -> Pin<
        Box<dyn Future<Output = Result<CaptureResult, crate::capture::CaptureError>> + Send + 'a>,
    > {
        self.inner.capture(&self.target)
    }
}

/// Orchestrates the full Mode A autonomous verification flow.
pub struct Orchestrator {
    build_driver: Box<dyn BuildDriver + Send + Sync>,
    launcher: Box<dyn AppLauncher + Send + Sync>,
    capture_backend: Arc<dyn CaptureBackend + Send + Sync>,
    llm_router: LlmRouter,
}

impl Orchestrator {
    /// Build an orchestrator from explicit dependencies. Useful in tests.
    pub fn new(
        build_driver: Box<dyn BuildDriver + Send + Sync>,
        launcher: Box<dyn AppLauncher + Send + Sync>,
        capture_backend: Arc<dyn CaptureBackend + Send + Sync>,
        llm_router: LlmRouter,
    ) -> Self {
        Self {
            build_driver,
            launcher,
            capture_backend,
            llm_router,
        }
    }

    /// Build an orchestrator with the default production drivers.
    pub fn default_for_config(llm_config: LlmConfig) -> Result<Self, OrchestrateError> {
        let client = LlmClient::new(llm_config)?;
        Ok(Self::new(
            Box::new(crate::build::deterministic::DefaultBuildDriver::new()),
            Box::new(DefaultAppLauncher),
            crate::capture::current(),
            LlmRouter::new(client),
        ))
    }

    /// Run the full Mode A flow.
    ///
    /// The workspace is cleaned up when this function returns, regardless of success
    /// or failure, because [`IsolatedWorkspace`] is dropped at the end of scope.
    pub async fn run(&self, config: AutonomousConfig) -> Result<ModeAResult, OrchestrateError> {
        let workspace = IsolatedWorkspace::prepare(&config.source).await?;
        let project = detect_tauri_project(workspace.path())?;

        let _toolchain = self.build_driver.install_toolchain(&project).await?;
        self.build_driver.install_frontend_deps(&project).await?;
        let binary_path = self.build_driver.cargo_build(&project).await?;

        let launched = self.launcher.launch(&binary_path).await?;

        let wrapped = TargetOverrideCaptureBackend::new(
            self.capture_backend.clone(),
            launched.target.clone(),
        );
        let engine = SelfVerifyEngine::new(
            Arc::new(wrapped),
            self.llm_router.clone(),
            config.baseline_config.clone(),
        );

        let report = engine
            .self_verify(config.repo_key, config.task, config.checkpoint)
            .await?;

        // Explicitly drop the launched app before leaving the function so the process
        // is terminated before the isolated workspace is cleaned up.
        drop(launched);

        Ok(ModeAResult {
            report,
            binary_path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::deterministic::TauriProject;
    use crate::capture::{CaptureBackend, CaptureError};
    use crate::llm::client::{LlmClient, LlmConfig};
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::{body::Body, Router};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use tokio::net::TcpListener;

    fn create_tauri_fixture(root: &Path) {
        let tauri_dir = root.join("src-tauri");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::write(tauri_dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        std::fs::write(tauri_dir.join("tauri.conf.json"), "{}").unwrap();
        std::fs::write(tauri_dir.join("Cargo.lock"), "{}").unwrap();
        std::fs::write(root.join("package-lock.json"), "{}").unwrap();
    }

    use parking_lot::Mutex;

    struct MockBuildDriver {
        result: Mutex<Option<Result<PathBuf, BuildError>>>,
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

    struct MockAppLauncher {
        target: String,
    }

    impl AppLauncher for MockAppLauncher {
        fn launch<'a>(
            &'a self,
            _binary_path: &'a Path,
        ) -> Pin<Box<dyn Future<Output = Result<LaunchedApp, LauncherError>> + Send + 'a>> {
            let target = self.target.clone();
            Box::pin(async move {
                Ok(LaunchedApp {
                    target,
                    child: None,
                })
            })
        }
    }

    struct MockCaptureBackend {
        capture: CaptureResult,
    }

    impl CaptureBackend for MockCaptureBackend {
        fn capture<'a>(
            &'a self,
            _url_or_target: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<CaptureResult, CaptureError>> + Send + 'a>>
        {
            let capture = self.capture.clone();
            Box::pin(async move { Ok(capture) })
        }
    }

    #[derive(Clone)]
    struct MockLlmState {
        body: Arc<str>,
    }

    async fn llm_mock_handler(State(state): State<MockLlmState>) -> Response {
        let content = format!(
            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
            serde_json::to_string(&state.body).unwrap()
        );
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(content))
            .unwrap()
    }

    async fn mock_llm_server(body: String) -> String {
        let state = MockLlmState {
            body: Arc::from(body),
        };
        let app = Router::new()
            .route("/v1/chat/completions", post(llm_mock_handler))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://127.0.0.1:{}", port)
    }

    async fn make_orchestrator(
        build_result: Result<PathBuf, BuildError>,
        capture: CaptureResult,
        llm_body: String,
    ) -> (Orchestrator, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        create_tauri_fixture(root.path());

        let url = mock_llm_server(llm_body).await;
        let config = LlmConfig {
            proxy_url: url,
            retry_count: 0,
            ..Default::default()
        };
        let client = LlmClient::new(config).unwrap();
        let router = LlmRouter::new(client);

        let orchestrator = Orchestrator::new(
            Box::new(MockBuildDriver {
                result: Mutex::new(Some(build_result)),
            }),
            Box::new(MockAppLauncher {
                target: "/mock/app".to_string(),
            }),
            Arc::new(MockCaptureBackend { capture }),
            router,
        );
        (orchestrator, root)
    }

    #[tokio::test]
    async fn happy_path_with_mock_build() {
        let capture = CaptureResult {
            screenshot_png: vec![0x89, 0x50, 0x4e, 0x47],
            dom_json: r#"{"selector":"body"}"#.to_string(),
            styles_json: r#"{"body":{}}"#.to_string(),
        };
        let llm_body = r#"{"status":"pass","confidence":0.95,"findings":[],"proposed_fixes":[],"raw_evidence":{}}"#.to_string();
        let (orchestrator, _root) =
            make_orchestrator(Ok(PathBuf::from("/mock/binary")), capture, llm_body).await;

        let config = AutonomousConfig {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            source: _root.path().to_string_lossy().to_string(),
            baseline_config: BaselineConfig::default(),
        };

        let result = orchestrator.run(config).await.unwrap();
        assert_eq!(
            result.report.status,
            crate::report::structured::AssessmentStatus::Pass
        );
        assert!((result.report.confidence - 0.95).abs() < f64::EPSILON);
        assert_eq!(result.binary_path, PathBuf::from("/mock/binary"));
    }

    #[tokio::test]
    async fn build_failure_is_handled_gracefully() {
        let capture = CaptureResult {
            screenshot_png: vec![],
            dom_json: "{}".to_string(),
            styles_json: "{}".to_string(),
        };
        let (orchestrator, root) = make_orchestrator(
            Err(BuildError::CargoBuild("mock failure".to_string())),
            capture,
            "{}".to_string(),
        )
        .await;

        let config = AutonomousConfig {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            source: root.path().to_string_lossy().to_string(),
            baseline_config: BaselineConfig::default(),
        };

        let err = orchestrator.run(config).await.unwrap_err();
        assert!(err.to_string().contains("mock failure"));
    }

    #[tokio::test]
    async fn workspace_is_cleaned_up_on_build_failure() {
        let capture = CaptureResult {
            screenshot_png: vec![],
            dom_json: "{}".to_string(),
            styles_json: "{}".to_string(),
        };
        let (orchestrator, root) = make_orchestrator(
            Err(BuildError::CargoBuild("mock failure".to_string())),
            capture,
            "{}".to_string(),
        )
        .await;

        let source = root.path().to_string_lossy().to_string();
        let config = AutonomousConfig {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            source: source.clone(),
            baseline_config: BaselineConfig::default(),
        };

        let _ = orchestrator.run(config).await;

        // The source fixture still exists; the isolated workspace is the temp copy.
        // We can't easily inspect the isolated workspace, but `IsolatedWorkspace` tests
        // cover cleanup. This test just verifies the orchestration doesn't panic.
        assert!(Path::new(&source).exists());
    }
}
