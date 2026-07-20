use crate::mcp::tools::*;
use crate::tools::capture_baseline as capture_baseline_tool;
use crate::{BaselineConfig, CaptureResult};
use rmcp::{
    handler::server::wrapper::Parameters, model::*, tool, tool_handler, tool_router,
    ErrorData as McpError, ServerHandler,
};
use serde_json::json;

#[derive(Clone)]
pub struct TauriVerifyServer;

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
        _params: Parameters<VerifyAutonomousParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "verify_autonomous is not yet implemented.",
        )]))
    }

    /// Attach to a running Tauri dev server and verify the current UI state.
    #[tool(
        name = "verify_live",
        description = "Attach to a running Tauri dev server and verify the current UI state."
    )]
    async fn verify_live(
        &self,
        _params: Parameters<VerifyLiveParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "verify_live is not yet implemented.",
        )]))
    }

    /// Capture the current UI state and ask the vision model to verify it.
    #[tool(
        name = "self_verify",
        description = "Capture the current UI state and ask the vision model to verify it."
    )]
    async fn self_verify(
        &self,
        _params: Parameters<SelfVerifyParams>,
    ) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            "self_verify is not yet implemented.",
        )]))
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
    use rmcp::model::CallToolRequestParams;
    use rmcp::ServiceExt;
    use std::collections::HashSet;
    use std::sync::Arc;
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
        runtime_sorted.sort_by(|a, b| sort_by_name(a).cmp(&sort_by_name(b)));

        let mut file_sorted = file_array.clone();
        file_sorted.sort_by(|a, b| sort_by_name(a).cmp(&sort_by_name(b)));

        assert_eq!(
            runtime_sorted, file_sorted,
            "mcp-tools.json does not match the runtime tool definitions"
        );
    }
}
