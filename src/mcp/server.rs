use crate::mcp::tools::*;
use crate::report::human::report_to_markdown;
use crate::report::structured::{AssessmentStatus, VerifyReport};
use crate::tools::capture_baseline as capture_baseline_tool;
use crate::tools::verify_autonomous as verify_autonomous_tool;
use crate::tools::verify_live as verify_live_tool;
use crate::verify::self_verify::{SelfVerifyEngine, SelfVerifyError};
use crate::{BaselineConfig, CaptureResult};
use rmcp::{
    handler::server::wrapper::Parameters, model::*, tool, tool_handler, tool_router,
    ErrorData as McpError, ServerHandler,
};
use serde_json::json;

#[derive(Clone)]
pub struct TauriVerifyServer;

impl Default for TauriVerifyServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router]
impl TauriVerifyServer {
    pub fn new() -> Self {
        Self
    }

    /// Run a full autonomous verification from an isolated, deterministic build.
    #[tool(
        name = "verify_autonomous",
        description = "Run a full autonomous verification from an isolated, deterministic build."
    )]
    async fn verify_autonomous(
        &self,
        params: Parameters<VerifyAutonomousParams>,
    ) -> Result<CallToolResult, McpError> {
        let Parameters(args) = params;
        match verify_autonomous_tool::verify_autonomous(args).await {
            Ok(report) => Self::format_report_result(&report),
            Err(e) => Err(McpError::internal_error(
                format!("verify_autonomous failed: {e}"),
                None,
            )),
        }
    }

    /// Attach to a running Tauri dev server and verify the current UI state.
    #[tool(
        name = "verify_live",
        description = "Attach to a running Tauri dev server and verify the current UI state."
    )]
    async fn verify_live(
        &self,
        params: Parameters<VerifyLiveParams>,
    ) -> Result<CallToolResult, McpError> {
        let engine = SelfVerifyEngine::default_for_baseline_config(BaselineConfig::default())
            .map_err(|e| {
                McpError::internal_error(format!("failed to build self_verify engine: {e}"), None)
            })?;
        self.run_verify_live_with_engine(params, &engine).await
    }

    async fn run_verify_live_with_engine(
        &self,
        params: Parameters<VerifyLiveParams>,
        engine: &SelfVerifyEngine,
    ) -> Result<CallToolResult, McpError> {
        let Parameters(args) = params;
        match verify_live_tool::verify_live_with_engine(
            args.clone(),
            engine,
            crate::live::discover::DEFAULT_INSPECTOR_URL,
        )
        .await
        {
            Ok(report) => Self::format_report_result(&report),
            Err(verify_live_tool::VerifyLiveError::Live(
                crate::live::error::LiveError::NoDevServer { repo_key, message },
            )) => {
                let report = VerifyReport {
                    assessment_id: format!(
                        "no-dev-server-{}",
                        chrono::Utc::now().timestamp_millis()
                    ),
                    repo_key,
                    task: args.task,
                    status: AssessmentStatus::Fail,
                    confidence: 0.0,
                    findings: vec![],
                    proposed_fixes: vec![],
                    raw_evidence: json!({
                        "error": message,
                        "inspector_url": "http://127.0.0.1:9222/json",
                    }),
                    screenshot_png: vec![],
                    baseline_diff: None,
                };
                Self::format_report_result(&report)
            }
            Err(e) => Err(McpError::internal_error(
                format!("verify_live failed: {e}"),
                None,
            )),
        }
    }

    fn format_report_result(report: &VerifyReport) -> Result<CallToolResult, McpError> {
        match report.status {
            AssessmentStatus::NeedsReview => {
                let markdown = report_to_markdown(report);
                Ok(CallToolResult::success(vec![ContentBlock::text(markdown)]))
            }
            _ => {
                let json = serde_json::to_string(report).map_err(|e| {
                    McpError::internal_error(format!("failed to serialize report: {e}"), None)
                })?;
                Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
            }
        }
    }

    /// Capture the current UI state and ask the vision model to verify it.
    #[tool(
        name = "self_verify",
        description = "Capture the current UI state and ask the vision model to verify it."
    )]
    async fn self_verify(
        &self,
        params: Parameters<SelfVerifyParams>,
    ) -> Result<CallToolResult, McpError> {
        let engine = SelfVerifyEngine::default_for_baseline_config(BaselineConfig::default())
            .map_err(|e| {
                McpError::internal_error(format!("failed to build self_verify engine: {e}"), None)
            })?;
        self.run_self_verify_with_engine(params, engine).await
    }

    async fn run_self_verify_with_engine(
        &self,
        params: Parameters<SelfVerifyParams>,
        engine: SelfVerifyEngine,
    ) -> Result<CallToolResult, McpError> {
        let Parameters(args) = params;
        let repo_key = args.repo_key.clone();
        let task = args.task.clone();

        match engine.self_verify(repo_key, task, args.checkpoint).await {
            Ok(report) => match report.status {
                AssessmentStatus::NeedsReview => {
                    let markdown = report_to_markdown(&report);
                    Ok(CallToolResult::success(vec![ContentBlock::text(markdown)]))
                }
                _ => {
                    let json = serde_json::to_string(&report).map_err(|e| {
                        McpError::internal_error(format!("failed to serialize report: {e}"), None)
                    })?;
                    Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
                }
            },
            Err(SelfVerifyError::Parse {
                raw_evidence,
                parse_error,
            }) => {
                let report = VerifyReport {
                    assessment_id: format!("parse-error-{}", chrono::Utc::now().timestamp_millis()),
                    repo_key: args.repo_key,
                    task: args.task,
                    status: AssessmentStatus::Fail,
                    confidence: 0.0,
                    findings: vec![],
                    proposed_fixes: vec![],
                    raw_evidence: serde_json::json!({
                        "parse_error": parse_error,
                        "raw_llm_response": raw_evidence,
                    }),
                    screenshot_png: vec![],
                    baseline_diff: None,
                };
                let json = serde_json::to_string(&report).map_err(|e| {
                    McpError::internal_error(
                        format!("failed to serialize parse-error report: {e}"),
                        None,
                    )
                })?;
                Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
            }
            Err(e) => Err(McpError::internal_error(
                format!("self_verify failed: {e}"),
                None,
            )),
        }
    }

    /// Capture the current UI state as a baseline for future comparisons.
    #[tool(
        name = "capture_baseline",
        description = "Capture the current UI state as a baseline for future comparisons."
    )]
    async fn capture_baseline(
        &self,
        params: Parameters<CaptureBaselineParams>,
    ) -> Result<CallToolResult, McpError> {
        let Parameters(args) = params;
        let dummy = CaptureResult {
            screenshot_png: vec![],
            dom_json: "{}".to_string(),
            styles_json: "{}".to_string(),
        };
        let config = BaselineConfig::default();
        match capture_baseline_tool::capture_baseline(
            args.repo_key,
            args.checkpoint,
            dummy,
            &config,
        )
        .await
        {
            Ok(path) => Ok(CallToolResult::success(vec![ContentBlock::text(format!(
                "capture_baseline stub stored at {}",
                path.display()
            ))])),
            Err(e) => Err(McpError::internal_error(
                format!("capture_baseline failed: {e}"),
                None,
            )),
        }
    }

    /// Approve a pending AI assessment.
    #[tool(
        name = "approve_assessment",
        description = "Approve a pending AI assessment."
    )]
    async fn approve_assessment(
        &self,
        _params: Parameters<ApproveAssessmentParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "approve_assessment is not yet implemented.",
        )]))
    }

    /// Apply a proposed fix from an AI assessment.
    #[tool(
        name = "apply_assessment_fix",
        description = "Apply a proposed fix from an AI assessment."
    )]
    async fn apply_assessment_fix(
        &self,
        _params: Parameters<ApplyAssessmentFixParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "apply_assessment_fix is not yet implemented.",
        )]))
    }

    /// Reject a pending AI assessment.
    #[tool(
        name = "reject_assessment",
        description = "Reject a pending AI assessment."
    )]
    async fn reject_assessment(
        &self,
        _params: Parameters<RejectAssessmentParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "reject_assessment is not yet implemented.",
        )]))
    }

    /// Add a comment to a pending AI assessment.
    #[tool(
        name = "add_assessment_comment",
        description = "Add a comment to a pending AI assessment."
    )]
    async fn add_assessment_comment(
        &self,
        _params: Parameters<AddAssessmentCommentParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "add_assessment_comment is not yet implemented.",
        )]))
    }

    /// Health check for the MCP server.
    #[tool(name = "health/ping", description = "Health check for the MCP server.")]
    fn health_ping(&self) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            json!({"status": "ok"}).to_string(),
        )]))
    }
}

#[tool_handler(
    name = "tauri-app-verify",
    version = "0.1.0",
    instructions = "MCP server for verifying Tauri app UI changes. Tools: verify_autonomous, verify_live, self_verify, capture_baseline, approve_assessment, apply_assessment_fix, reject_assessment, add_assessment_comment, health/ping."
)]
impl ServerHandler for TauriVerifyServer {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::client::LlmConfig;
    use crate::llm::routing::LlmRouter;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::Router;
    use rmcp::handler::server::wrapper::Parameters;
    use rmcp::model::CallToolRequestParams;
    use rmcp::ServiceExt;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;
    use tokio::time::Duration;

    #[test]
    fn list_tools_returns_all_nine() {
        let router = TauriVerifyServer::tool_router();
        let tools = router.list_all();
        assert_eq!(tools.len(), 9);

        let expected: HashSet<_> = [
            VERIFY_AUTONOMOUS,
            VERIFY_LIVE,
            SELF_VERIFY,
            CAPTURE_BASELINE,
            APPROVE_ASSESSMENT,
            APPLY_ASSESSMENT_FIX,
            REJECT_ASSESSMENT,
            ADD_ASSESSMENT_COMMENT,
            HEALTH_PING,
        ]
        .into_iter()
        .collect();

        let names: HashSet<_> = tools.iter().map(|t| t.name.as_ref()).collect();
        for name in &expected {
            assert!(names.contains(name), "missing tool {}", name);
        }
        assert!(router.has_route(HEALTH_PING));
    }

    #[tokio::test]
    async fn stdio_server_initializes_and_lists_tools() -> anyhow::Result<()> {
        let server = TauriVerifyServer::new();
        let (server_read, client_write) = tokio::io::duplex(4096);
        let (client_read, server_write) = tokio::io::duplex(4096);

        let server_handle = tokio::spawn(async move {
            let service = server.serve((server_read, server_write)).await?;
            service.waiting().await?;
            anyhow::Ok(())
        });

        let client = ().serve((client_read, client_write)).await?;
        let tools = client.list_all_tools().await?;
        assert_eq!(tools.len(), 9);

        let result = client
            .call_tool(CallToolRequestParams::new(HEALTH_PING))
            .await?;
        let text = result
            .content
            .into_iter()
            .next()
            .and_then(|c| c.as_text().map(|t| t.text.clone()))
            .unwrap_or_default();
        assert!(text.contains("ok"), "health/ping did not return ok: {text}");

        let err = client
            .call_tool(CallToolRequestParams::new("unknown_tool"))
            .await;
        assert!(err.is_err(), "unknown tool should return an error");

        client.cancel().await?;
        server_handle.abort();
        let _ = server_handle.await;
        Ok(())
    }

    #[tokio::test]
    async fn sse_endpoint_reachable_on_localhost() -> anyhow::Result<()> {
        use rmcp::transport::streamable_http_server::{
            session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
        };
        use rmcp::{
            model::{ClientCapabilities, ClientInfo, Implementation},
            transport::StreamableHttpClientTransport,
            ServiceExt,
        };
        use tokio_util::sync::CancellationToken;

        let ct = CancellationToken::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();

        let ct2 = ct.clone();
        let service = StreamableHttpService::new(
            || Ok(TauriVerifyServer::new()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default().with_cancellation_token(ct2.child_token()),
        );
        let router = axum::Router::new().nest_service("/mcp", service);
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            ct2.cancelled().await;
        });
        tokio::spawn(async move { server.await });

        tokio::time::sleep(Duration::from_millis(100)).await;

        let transport =
            StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{}/mcp", port));
        let client_info = ClientInfo::new(
            ClientCapabilities::default(),
            Implementation::new("tauri-app-verify-test", "0.0.1"),
        );
        let client = client_info.serve(transport).await?;

        let tools = client.list_tools(Default::default()).await?;
        assert_eq!(tools.tools.len(), 9);

        let result = client
            .call_tool(CallToolRequestParams::new(HEALTH_PING))
            .await?;
        let text = result
            .content
            .into_iter()
            .next()
            .and_then(|c| c.as_text().map(|t| t.text.clone()))
            .unwrap_or_default();
        assert!(text.contains("ok"), "health/ping did not return ok: {text}");

        client.cancel().await?;
        ct.cancel();
        Ok(())
    }

    #[tokio::test]
    async fn self_verify_tool_returns_json_for_high_confidence() {
        let content = r#"{"status":"pass","confidence":0.95,"findings":[],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = make_mock_engine(content).await;
        let server = TauriVerifyServer::new();
        let params = Parameters(SelfVerifyParams {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
        });

        let result = server
            .run_self_verify_with_engine(params, engine)
            .await
            .unwrap();
        let text = result
            .content
            .into_iter()
            .next()
            .and_then(|c| c.as_text().map(|t| t.text.clone()))
            .expect("result should contain text");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["status"], "pass");
        assert_eq!(value["confidence"], 0.95);
        assert!(value.get("screenshot_png").is_none());
    }

    #[tokio::test]
    async fn self_verify_tool_returns_markdown_for_needs_review() {
        let content = r#"{"status":"needs_review","confidence":0.82,"findings":[{"check":{"name":"alignment","description":"","status":"fail","details":""},"detail":"Alignment is off."}],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = make_mock_engine(content).await;
        let server = TauriVerifyServer::new();
        let params = Parameters(SelfVerifyParams {
            repo_key: "repo".to_string(),
            task: "Check alignment".to_string(),
            checkpoint: None,
        });

        let result = server
            .run_self_verify_with_engine(params, engine)
            .await
            .unwrap();
        let text = result
            .content
            .into_iter()
            .next()
            .and_then(|c| c.as_text().map(|t| t.text.clone()))
            .expect("result should contain text");
        assert!(text.contains("# AI Assessment Report"));
        assert!(text.contains("needs_review"));
        assert!(text.contains("data:image/png;base64,"));
        assert!(text.contains("Alignment is off."));
    }

    #[tokio::test]
    async fn self_verify_tool_returns_fail_report_with_raw_evidence_for_invalid_json() {
        let content = "not valid json";
        let engine = make_mock_engine(content).await;
        let server = TauriVerifyServer::new();
        let params = Parameters(SelfVerifyParams {
            repo_key: "repo".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
        });

        let result = server
            .run_self_verify_with_engine(params, engine)
            .await
            .unwrap();
        let text = result
            .content
            .into_iter()
            .next()
            .and_then(|c| c.as_text().map(|t| t.text.clone()))
            .expect("result should contain text");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["status"], "fail");
        assert_eq!(value["confidence"], 0.0);
        let raw = value["raw_evidence"]
            .as_object()
            .expect("raw_evidence should be an object");
        assert!(raw["raw_llm_response"]
            .as_str()
            .unwrap()
            .contains("not valid json"));
    }

    struct MockCaptureBackend;

    impl crate::capture::CaptureBackend for MockCaptureBackend {
        fn capture<'a>(
            &'a self,
            _url_or_target: &'a str,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<CaptureResult, crate::capture::CaptureError>,
                    > + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                Ok(CaptureResult {
                    screenshot_png: vec![0x89, 0x50, 0x4e, 0x47],
                    dom_json: r#"{"selector":"body"}"#.to_string(),
                    styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
                })
            })
        }
    }

    #[derive(Clone)]
    struct MockLlmState {
        count: Arc<AtomicU32>,
        body: Arc<str>,
    }

    async fn llm_mock_handler(State(state): State<MockLlmState>) -> Response {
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
        let state = MockLlmState {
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
            Arc::new(MockCaptureBackend),
            router,
            BaselineConfig::default(),
        )
    }

    #[test]
    fn mcp_tools_json_matches_runtime_tool_definitions() {
        let tools = TauriVerifyServer::tool_router().list_all();
        let runtime = serde_json::to_value(tools).unwrap();
        let runtime_array = runtime
            .as_array()
            .expect("runtime tools should be an array");

        let file = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("mcp-tools.json"),
        )
        .expect("mcp-tools.json should exist");
        let file_value: serde_json::Value =
            serde_json::from_str(&file).expect("mcp-tools.json should be valid JSON");
        let file_array = file_value
            .as_array()
            .expect("mcp-tools.json should contain an array");

        let sort_by_name = |value: &serde_json::Value| {
            value
                .as_object()
                .and_then(|o| o.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string()
        };

        let mut runtime_sorted = runtime_array.clone();
        runtime_sorted.sort_by_key(|a| sort_by_name(a));

        let mut file_sorted = file_array.clone();
        file_sorted.sort_by_key(|a| sort_by_name(a));

        assert_eq!(
            runtime_sorted, file_sorted,
            "mcp-tools.json does not match the runtime tool definitions"
        );
    }
}
