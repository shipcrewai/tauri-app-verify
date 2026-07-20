use crate::live::attach::LiveSession;
use crate::live::capture::capture_screenshot;
use crate::live::discover::find_target_page_at;
use crate::live::error::LiveError;
use crate::live::watch::watch_for_changes;
use crate::mcp::tools::VerifyLiveParams;
use crate::report::structured::VerifyReport;
use crate::verify::self_verify::SelfVerifyEngine;
use crate::CaptureResult;
use thiserror::Error;

/// Errors that can occur during `verify_live`.
#[derive(Debug, Error)]
pub enum VerifyLiveError {
    #[error("live discovery/attach failed: {0}")]
    Live(#[from] LiveError),
    #[error("self_verify failed: {0}")]
    SelfVerify(#[from] crate::verify::self_verify::SelfVerifyError),
    #[error("LLM engine failed: {0}")]
    Llm(#[from] crate::llm::client::LlmError),
}

/// Production entry point: attach to a running Tauri dev server and verify the
/// current UI state.
pub async fn verify_live(params: VerifyLiveParams) -> Result<VerifyReport, VerifyLiveError> {
    let baseline_config = crate::BaselineConfig::default();
    let engine = SelfVerifyEngine::default_for_baseline_config(baseline_config)?;
    verify_live_with_engine(
        params,
        &engine,
        crate::live::discover::DEFAULT_INSPECTOR_URL,
    )
    .await
}

/// Attach to a running dev server using the provided `SelfVerifyEngine` for the
/// assessment step.
pub async fn verify_live_with_engine(
    params: VerifyLiveParams,
    engine: &SelfVerifyEngine,
    inspector_url: &str,
) -> Result<VerifyReport, VerifyLiveError> {
    let page = find_target_page_at(inspector_url, &params.repo_key).await?;
    let mut session = LiveSession::connect(&page.web_socket_debugger_url).await?;

    if params.watch_changes.unwrap_or(false) {
        watch_for_changes(&mut session, 500, Some(10_000)).await?;
    }

    let dom_json = session.capture_dom().await?;
    let styles_json = session.capture_styles().await?;
    let screenshot_png = capture_screenshot().await?;
    session.close().await.ok();

    let capture = CaptureResult {
        screenshot_png,
        dom_json,
        styles_json,
    };

    Ok(engine
        .self_verify_with_capture(params.repo_key, params.task, params.checkpoint, capture)
        .await?)
}

/// Verify using an already-captured state. This is the test-friendly hook for
/// the full self-verify pipeline without requiring a live dev server.
pub async fn verify_live_with_capture(
    params: VerifyLiveParams,
    engine: &SelfVerifyEngine,
    capture: CaptureResult,
) -> Result<VerifyReport, VerifyLiveError> {
    Ok(engine
        .self_verify_with_capture(params.repo_key, params.task, params.checkpoint, capture)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::client::LlmConfig;
    use crate::llm::routing::LlmRouter;
    use crate::verify::self_verify::SelfVerifyEngine;
    use crate::BaselineConfig;
    use crate::CaptureResult;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::Router;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;

    #[derive(Clone)]
    struct MockState {
        count: Arc<AtomicU32>,
        body: Arc<str>,
    }

    async fn llm_mock_handler(State(state): State<MockState>) -> Response {
        state.count.fetch_add(1, Ordering::SeqCst);
        let content = format!(
            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
            serde_json::to_string(&state.body).unwrap()
        );
        Response::builder()
            .status(StatusCode::OK)
            .body(Body::from(content))
            .unwrap()
    }

    async fn make_mock_engine(content: &str) -> SelfVerifyEngine {
        let state = MockState {
            count: Arc::new(AtomicU32::new(0)),
            body: Arc::from(content),
        };
        let app = Router::new()
            .route("/v1/chat/completions", post(llm_mock_handler))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let url = format!("http://127.0.0.1:{}", port);

        let config = LlmConfig {
            proxy_url: url,
            retry_count: 0,
            ..Default::default()
        };
        let client = crate::llm::client::LlmClient::new(config).unwrap();
        let router = LlmRouter::new(client);
        SelfVerifyEngine::new(
            Arc::new(crate::capture::UnsupportedBackend),
            router,
            BaselineConfig::default(),
        )
    }

    fn sample_capture() -> CaptureResult {
        CaptureResult {
            screenshot_png: vec![0x89, 0x50, 0x4e, 0x47],
            dom_json: r#"{"selector":"body"}"#.to_string(),
            styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
        }
    }

    #[tokio::test]
    async fn happy_path_with_mock_capture_returns_report() {
        let content = r#"{"status":"pass","confidence":0.95,"findings":[],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = make_mock_engine(content).await;
        let params = VerifyLiveParams {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            watch_changes: Some(false),
        };
        let report = verify_live_with_capture(params, &engine, sample_capture())
            .await
            .unwrap();
        assert_eq!(
            report.status,
            crate::report::structured::AssessmentStatus::Pass
        );
        assert!((report.confidence - 0.95).abs() < f64::EPSILON);
    }

    #[tokio::test]
    async fn missing_dev_server_returns_no_dev_server_error() {
        // Bind to a free port so the inspector endpoint is definitely not reachable.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let _guard = listener;
        let inspector_url = format!("http://127.0.0.1:{}/json", port);
        let engine = make_mock_engine(
            r#"{"status":"pass","confidence":0.95,"findings":[],"proposed_fixes":[],"raw_evidence":{}}"#,
        )
        .await;
        let params = VerifyLiveParams {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            watch_changes: Some(false),
        };
        let err = verify_live_with_engine(params, &engine, &inspector_url)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no dev server found"));
    }
}
