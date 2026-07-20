use crate::llm::client::{ChatCompletionRequest, LlmClient, LlmError, LlmResponse};
use std::time::Duration;
use tokio::time::sleep;

/// Router that wraps an [`LlmClient`] with retry logic and response inspection.
///
/// Cloud fallback is intentionally **not** implemented here; the LiteLLM proxy
/// handles model-group fallbacks. This router only applies client-side timeout
/// and retry policy.
#[derive(Debug, Clone)]
pub struct LlmRouter {
    client: LlmClient,
}

/// Result of a successful routed completion after zero or more retries.
#[derive(Debug, Clone)]
pub struct CompletionOutcome {
    pub response: LlmResponse,
    pub attempts: u32,
}

impl LlmRouter {
    /// Wrap an existing client.
    pub fn new(client: LlmClient) -> Self {
        Self { client }
    }

    /// Return the underlying configuration.
    pub fn config(&self) -> &crate::llm::client::LlmConfig {
        self.client.config()
    }

    /// Send a completion request, retrying transient failures up to the configured
    /// `retry_count`.
    pub async fn complete_with_retry(
        &self,
        request: ChatCompletionRequest,
    ) -> Result<CompletionOutcome, LlmError> {
        let max_attempts = self.client.config().retry_count.saturating_add(1);
        let mut last_error: Option<LlmError> = None;

        for attempt in 1..=max_attempts {
            match self.client.complete(request.clone()).await {
                Ok(response) => {
                    return Ok(CompletionOutcome {
                        response,
                        attempts: attempt,
                    });
                }
                Err(err) if err.is_transient() && attempt < max_attempts => {
                    tracing::warn!(attempt, error = %err, "transient LLM failure, retrying");
                    last_error = Some(err);
                    // Exponential backoff: 250ms, 500ms, ...
                    sleep(Duration::from_millis(
                        250 * 2u64.pow(attempt.saturating_sub(1)),
                    ))
                    .await;
                }
                Err(err) => return Err(err),
            }
        }

        Err(last_error.unwrap_or_else(|| {
            LlmError::Config("exhausted retries without a recorded error".to_string())
        }))
    }
}

/// Attempt to extract a `confidence` field from a JSON response.
///
/// This is a convenience helper for callers that expect the LLM to return
/// structured JSON such as the `ai_assessment` schema.
pub fn extract_confidence(content: &str) -> Option<f32> {
    let value: serde_json::Value = serde_json::from_str(content).ok()?;
    value
        .get("confidence")
        .and_then(|v| v.as_f64())
        .map(|f| f.clamp(0.0, 1.0) as f32)
}

/// Returns true if the extracted confidence is below the low-confidence threshold.
pub fn is_low_confidence(content: &str, threshold: f32) -> Option<f32> {
    extract_confidence(content).filter(|c| *c < threshold)
}

/// A lightweight heuristic that catches natural-language refusals.
/// OpenAI-style refusals are already returned as [`LlmError::Refusal`] by the
/// client; this catches cases where the model embeds a refusal in message content.
pub fn detect_refusal(content: &str) -> Option<String> {
    let lower = content.to_ascii_lowercase();
    let markers = ["refuse", "i cannot", "i can't", "unable to", "not able to"];
    if markers.iter().any(|m| lower.contains(m)) {
        Some(content.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::client::{ChatMessage, ContentPart, LlmConfig, LlmError};
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::{body::Body, Router};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;

    #[derive(Clone)]
    struct MockState {
        count: Arc<AtomicU32>,
        handler: Arc<dyn Fn(u32) -> (u16, String) + Send + Sync + 'static>,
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

    fn test_request() -> ChatCompletionRequest {
        ChatCompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
        }
    }

    #[tokio::test]
    async fn retry_happens_on_transient_failures() {
        let url = run_mock_server(|count| {
            if count < 3 {
                return (500, "server error".to_string());
            }
            (
                200,
                r#"{"choices":[{"message":{"role":"assistant","content":"pass"}}]}"#.to_string(),
            )
        })
        .await;

        let config = LlmConfig {
            proxy_url: url,
            retry_count: 3,
            ..Default::default()
        };

        let client = crate::llm::client::LlmClient::new(config).unwrap();
        let router = LlmRouter::new(client);

        let outcome = router.complete_with_retry(test_request()).await.unwrap();
        assert_eq!(outcome.attempts, 3);
        assert_eq!(outcome.response.content, "pass");
    }

    #[tokio::test]
    async fn retry_exhausted_returns_last_error() {
        let url = run_mock_server(|_| (500, "server error".to_string())).await;

        let config = LlmConfig {
            proxy_url: url,
            retry_count: 2,
            ..Default::default()
        };

        let client = crate::llm::client::LlmClient::new(config).unwrap();
        let router = LlmRouter::new(client);

        let err = router
            .complete_with_retry(test_request())
            .await
            .unwrap_err();
        assert!(matches!(err, LlmError::HttpStatus(_)));
    }

    #[test]
    fn extract_confidence_from_json() {
        let content = r#"{"status":"needs_review","confidence":0.55}"#;
        assert!((extract_confidence(content).unwrap() - 0.55).abs() < f32::EPSILON);
        assert_eq!(is_low_confidence(content, 0.7).unwrap(), 0.55);
    }

    #[test]
    fn detect_refusal_catches_natural_language() {
        assert!(detect_refusal("I cannot help with that request.").is_some());
        assert!(detect_refusal("This looks good.").is_none());
    }
}
