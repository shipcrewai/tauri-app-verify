use crate::capture::CaptureBackend;
use crate::llm::client::{ChatCompletionRequest, LlmConfig, LlmError};
use crate::llm::routing::LlmRouter;
use crate::llm::vision_prompt::VisionPrompt;
use crate::report::structured::{AiAssessment, AssessmentStatus, VerifyReport};
use crate::storage::baseline;
use crate::verify::diff::diff_capture_against_baseline;
use crate::{BaselineConfig, CaptureResult};
use std::sync::Arc;
use thiserror::Error;

/// Errors that can occur during the self-verify orchestration.
#[derive(Debug, Error)]
pub enum SelfVerifyError {
    #[error("capture failed: {0}")]
    Capture(#[from] crate::capture::CaptureError),
    #[error("baseline error: {0}")]
    Baseline(#[from] baseline::BaselineError),
    #[error("diff error: {0}")]
    Diff(#[from] crate::verify::diff::DiffError),
    #[error("llm error: {0}")]
    Llm(#[from] LlmError),
    #[error("parse error: {parse_error}\nraw evidence:\n{raw_evidence}")]
    Parse {
        parse_error: String,
        raw_evidence: String,
    },
}

/// Orchestrates capture, optional baseline diff, LLM assessment, and report
/// construction for the `self_verify` tool.
pub struct SelfVerifyEngine {
    capture_backend: Arc<dyn CaptureBackend + Send + Sync>,
    llm_router: LlmRouter,
    baseline_config: BaselineConfig,
}

impl SelfVerifyEngine {
    /// Create a new engine from its dependencies.
    pub fn new(
        capture_backend: Arc<dyn CaptureBackend + Send + Sync>,
        llm_router: LlmRouter,
        baseline_config: BaselineConfig,
    ) -> Self {
        Self {
            capture_backend,
            llm_router,
            baseline_config,
        }
    }

    /// Build an engine with the default capture backend and LLM configuration.
    ///
    /// This is the production entry point used by the MCP tool.
    pub fn default_for_baseline_config(baseline_config: BaselineConfig) -> Result<Self, LlmError> {
        let capture_backend = crate::capture::current();
        let llm_config = LlmConfig::from_env().unwrap_or_default();
        let client = crate::llm::client::LlmClient::new(llm_config)?;
        let router = LlmRouter::new(client);
        Ok(Self::new(capture_backend, router, baseline_config))
    }

    /// Run the full self-verify flow and return a structured report.
    pub async fn self_verify(
        &self,
        repo_key: String,
        task: String,
        checkpoint: Option<String>,
    ) -> Result<VerifyReport, SelfVerifyError> {
        let capture = self.capture_backend.capture(&repo_key).await?;
        self.self_verify_with_capture(repo_key, task, checkpoint, capture)
            .await
    }

    /// Run the assessment portion of self-verify using an already-captured state.
    pub async fn self_verify_with_capture(
        &self,
        repo_key: String,
        task: String,
        checkpoint: Option<String>,
        capture: CaptureResult,
    ) -> Result<VerifyReport, SelfVerifyError> {
        let baseline_diff = if let Some(checkpoint) = checkpoint.as_ref() {
            let baseline =
                baseline::load_baseline(&repo_key, checkpoint, &self.baseline_config.baseline_dir)?;
            Some(diff_capture_against_baseline(&capture, &baseline)?)
        } else {
            None
        };

        let request = self.build_prompt(&task, &capture, baseline_diff.as_ref());
        let outcome = self.llm_router.complete_with_retry(request).await?;
        let mut assessment = parse_ai_assessment(&outcome.response.content)?;
        let _ = assessment.normalize();

        let status = confidence_tier(assessment.confidence);
        let assessment_id = format!(
            "{}-{}",
            repo_key.replace('/', "_"),
            chrono::Utc::now().timestamp_millis()
        );

        Ok(VerifyReport {
            assessment_id,
            repo_key,
            task,
            status,
            confidence: assessment.confidence,
            findings: assessment.findings,
            proposed_fixes: assessment.proposed_fixes,
            raw_evidence: assessment.raw_evidence,
            screenshot_png: capture.screenshot_png,
            baseline_diff,
        })
    }

    fn build_prompt(
        &self,
        task: &str,
        capture: &CaptureResult,
        baseline_diff: Option<&crate::verify::diff::DiffResult>,
    ) -> ChatCompletionRequest {
        let mut prompt = task.to_string();

        if let Some(diff) = baseline_diff {
            prompt.push_str("\n\nBaseline diff context:\n");
            prompt.push_str(&format!(
                "- image_diff_ratio: {:.4}\n",
                diff.image_diff_ratio
            ));
            prompt.push_str(&format!(
                "- dom_drift_summary: {}\n",
                diff.dom_drift_summary
            ));
            if !diff.changed_selectors.is_empty() {
                prompt.push_str(&format!(
                    "- changed_selectors: {}\n",
                    diff.changed_selectors.join(", ")
                ));
            }
        }

        prompt.push_str("\n\nRespond with a JSON object matching the ai_assessment schema:\n");
        prompt.push_str(
            "{ \"status\": \"pass\" | \"needs_review\" | \"fail\", \"confidence\": 0.0-1.0, \"findings\": [...], \"proposed_fixes\": [...], \"raw_evidence\": {} }\n"
        );
        prompt.push_str(
            "Each finding should contain { \"check\": { \"name\", \"description\", \"status\", \"details\" }, \"detail\" }."
        );

        VisionPrompt::new(prompt, capture.screenshot_png.clone())
            .with_dom(capture.dom_json.clone())
            .with_styles(capture.styles_json.clone())
            .build(self.llm_router.config().model.clone())
    }
}

/// Map a confidence value to the workflow status tier.
///
/// Tiers: >0.9 high (pass), 0.7–0.9 medium (needs_review), <0.7 low (fail).
fn confidence_tier(confidence: f64) -> AssessmentStatus {
    if confidence > 0.9 {
        AssessmentStatus::Pass
    } else if confidence >= 0.7 {
        AssessmentStatus::NeedsReview
    } else {
        AssessmentStatus::Fail
    }
}

/// Parse an LLM response into an [`AiAssessment`], stripping Markdown code
/// fences if present.
fn parse_ai_assessment(content: &str) -> Result<AiAssessment, SelfVerifyError> {
    let cleaned = strip_code_fences(content);
    let mut assessment: AiAssessment =
        serde_json::from_str(&cleaned).map_err(|e| SelfVerifyError::Parse {
            parse_error: e.to_string(),
            raw_evidence: content.to_string(),
        })?;

    if let Err(e) = assessment.normalize() {
        return Err(SelfVerifyError::Parse {
            parse_error: e.to_string(),
            raw_evidence: content.to_string(),
        });
    }

    Ok(assessment)
}

fn strip_code_fences(content: &str) -> String {
    let trimmed = content.trim();
    if trimmed.starts_with("```") {
        let lines: Vec<&str> = trimmed.lines().collect();
        if lines.is_empty() {
            return trimmed.to_string();
        }
        let start = if lines[0].starts_with("```") { 1 } else { 0 };
        let end = if lines.last().map(|l| l.starts_with("```")).unwrap_or(false) {
            lines.len().saturating_sub(1)
        } else {
            lines.len()
        };
        lines[start..end].join("\n")
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{CaptureBackend, CaptureError};
    use crate::llm::client::LlmConfig;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::{body::Body, Router};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;

    fn sample_capture() -> CaptureResult {
        CaptureResult {
            screenshot_png: vec![0x89, 0x50, 0x4e, 0x47],
            dom_json: r#"{"selector":"body"}"#.to_string(),
            styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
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
    struct MockState {
        count: Arc<AtomicU32>,
        handler: Arc<dyn Fn(u32) -> (u16, String) + Send + Sync>,
    }

    async fn mock_handler(State(state): State<MockState>) -> Response {
        let prev = state.count.fetch_add(1, Ordering::SeqCst);
        let current = prev + 1;
        let (status, body) = (state.handler)(current);
        Response::builder()
            .status(StatusCode::from_u16(status).unwrap())
            .body(Body::from(body))
            .unwrap()
    }

    async fn run_mock_server<F>(handler: F) -> String
    where
        F: Fn(u32) -> (u16, String) + Send + Sync + 'static,
    {
        let state = MockState {
            count: Arc::new(AtomicU32::new(0)),
            handler: Arc::new(handler),
        };
        let app = Router::new()
            .route("/v1/chat/completions", post(mock_handler))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://127.0.0.1:{}", port)
    }

    fn mock_llm_response(content: &str) -> String {
        format!(
            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
            serde_json::to_string(content).unwrap()
        )
    }

    async fn engine_with_mock_response(content: &str) -> SelfVerifyEngine {
        let content = content.to_string();
        let response = mock_llm_response(&content);
        let url = run_mock_server(move |_| (200, response.clone())).await;
        let config = LlmConfig {
            proxy_url: url,
            retry_count: 0,
            ..Default::default()
        };
        let client = crate::llm::client::LlmClient::new(config).unwrap();
        let router = LlmRouter::new(client);
        let baseline_config = BaselineConfig::default();
        SelfVerifyEngine::new(
            Arc::new(MockCaptureBackend {
                capture: sample_capture(),
            }),
            router,
            baseline_config,
        )
    }

    #[tokio::test]
    async fn happy_path_pass_for_high_confidence() {
        let body = r#"{"status":"pass","confidence":0.95,"findings":[{"check":{"name":"ui","description":"UI looks correct","status":"pass","details":""},"detail":"All good"}],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = engine_with_mock_response(body).await;
        let report = engine
            .self_verify("repo".to_string(), "Check UI".to_string(), None)
            .await
            .unwrap();
        assert_eq!(report.status, AssessmentStatus::Pass);
        assert!((report.confidence - 0.95).abs() < f64::EPSILON);
        assert_eq!(report.repo_key, "repo");
        assert_eq!(report.task, "Check UI");
        assert!(report.baseline_diff.is_none());
    }

    #[tokio::test]
    async fn medium_confidence_returns_needs_review() {
        let body = r#"{"status":"pass","confidence":0.82,"findings":[{"check":{"name":"ui","description":"","status":"needs_review","details":""},"detail":"Minor concern"}],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = engine_with_mock_response(body).await;
        let report = engine
            .self_verify("repo".to_string(), "Check UI".to_string(), None)
            .await
            .unwrap();
        assert_eq!(report.status, AssessmentStatus::NeedsReview);
    }

    #[tokio::test]
    async fn low_confidence_returns_fail() {
        let body = r#"{"status":"pass","confidence":0.55,"findings":[],"proposed_fixes":[],"raw_evidence":{}}"#;
        let engine = engine_with_mock_response(body).await;
        let report = engine
            .self_verify("repo".to_string(), "Check UI".to_string(), None)
            .await
            .unwrap();
        assert_eq!(report.status, AssessmentStatus::Fail);
    }

    #[tokio::test]
    async fn invalid_json_returns_parse_error_with_raw_evidence() {
        let body = "not valid json";
        let engine = engine_with_mock_response(body).await;
        let err = engine
            .self_verify("repo".to_string(), "Check UI".to_string(), None)
            .await
            .unwrap_err();
        match err {
            SelfVerifyError::Parse { raw_evidence, .. } => {
                assert_eq!(raw_evidence, "not valid json");
            }
            other => panic!("expected parse error, got {other}"),
        }
    }

    #[tokio::test]
    async fn json_wrapped_in_code_fences_is_parsed() {
        let body = "```json\n{\"status\":\"pass\",\"confidence\":0.95,\"findings\":[],\"proposed_fixes\":[],\"raw_evidence\":{}}\n```";
        let engine = engine_with_mock_response(body).await;
        let report = engine
            .self_verify("repo".to_string(), "Check UI".to_string(), None)
            .await
            .unwrap();
        assert_eq!(report.status, AssessmentStatus::Pass);
    }

    #[test]
    fn confidence_tier_mapping() {
        assert_eq!(confidence_tier(0.91), AssessmentStatus::Pass);
        assert_eq!(confidence_tier(0.9), AssessmentStatus::NeedsReview);
        assert_eq!(confidence_tier(0.7), AssessmentStatus::NeedsReview);
        assert_eq!(confidence_tier(0.69), AssessmentStatus::Fail);
        assert_eq!(confidence_tier(0.0), AssessmentStatus::Fail);
        assert_eq!(confidence_tier(1.0), AssessmentStatus::Pass);
    }

    #[test]
    fn strip_code_fences_works() {
        let fenced = "```json\n{\"x\":1}\n```";
        assert_eq!(strip_code_fences(fenced), "{\"x\":1}");

        let plain = "{\"x\":1}";
        assert_eq!(strip_code_fences(plain), "{\"x\":1}");
    }
}
