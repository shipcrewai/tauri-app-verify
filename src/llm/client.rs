use reqwest;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;

/// Errors that can occur when calling the LiteLLM proxy.
#[derive(Debug, Error)]
pub enum LlmError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("upstream returned HTTP {0}")]
    HttpStatus(reqwest::StatusCode),
    #[error("malformed response: {0}")]
    MalformedResponse(String),
    #[error("request timed out")]
    Timeout,
    #[error("model refused the request: {0}")]
    Refusal(String),
    #[error("configuration error: {0}")]
    Config(String),
}

impl LlmError {
    /// Returns true if the error is transient and worth retrying.
    pub fn is_transient(&self) -> bool {
        match self {
            LlmError::Timeout => true,
            LlmError::Network(e) => e.is_timeout() || e.is_connect(),
            LlmError::HttpStatus(status) => {
                status.is_server_error()
                    || *status == reqwest::StatusCode::TOO_MANY_REQUESTS
                    || *status == reqwest::StatusCode::REQUEST_TIMEOUT
            }
            _ => false,
        }
    }
}

/// Configuration for the LiteLLM proxy client.
///
/// Values can be loaded from environment variables using [`LlmConfig::from_env`].
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LlmConfig {
    /// Base URL of the LiteLLM proxy, e.g. `http://127.0.0.1:4000`.
    #[serde(default = "default_proxy_url")]
    pub proxy_url: String,
    /// Model name to send in the OpenAI-compatible request.
    #[serde(default = "default_model")]
    pub model: String,
    /// Per-request timeout in seconds.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Number of retries after the first failure.
    #[serde(default = "default_retries")]
    pub retry_count: u32,
    /// If true, disable cloud fallback so screenshots/DOM never leave the local machine.
    /// This is primarily a configuration hint; the actual fallback policy lives in the LiteLLM proxy.
    #[serde(default)]
    pub no_cloud: bool,
}

fn default_proxy_url() -> String {
    "http://127.0.0.1:4000".to_string()
}

fn default_model() -> String {
    "ollama/llama3.2-vision".to_string()
}

fn default_timeout() -> u64 {
    60
}

fn default_retries() -> u32 {
    2
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            proxy_url: default_proxy_url(),
            model: default_model(),
            timeout_secs: default_timeout(),
            retry_count: default_retries(),
            no_cloud: false,
        }
    }
}

impl LlmConfig {
    /// Load configuration from environment variables.
    ///
    /// Recognized variables:
    /// - `LITELLM_PROXY_URL`
    /// - `LITELLM_MODEL`
    /// - `LITELLM_TIMEOUT`
    /// - `LITELLM_RETRY_COUNT`
    /// - `NO_CLOUD` (`true`/`1`/`false`/`0`)
    pub fn from_env() -> Result<Self, String> {
        let mut cfg = Self::default();

        if let Ok(v) = std::env::var("LITELLM_PROXY_URL") {
            cfg.proxy_url = v;
        }
        if let Ok(v) = std::env::var("LITELLM_MODEL") {
            cfg.model = v;
        }
        if let Ok(v) = std::env::var("LITELLM_TIMEOUT") {
            cfg.timeout_secs = v
                .parse()
                .map_err(|_| "LITELLM_TIMEOUT must be a positive integer")?;
        }
        if let Ok(v) = std::env::var("LITELLM_RETRY_COUNT") {
            cfg.retry_count = v
                .parse()
                .map_err(|_| "LITELLM_RETRY_COUNT must be a non-negative integer")?;
        }
        if let Ok(v) = std::env::var("NO_CLOUD") {
            cfg.no_cloud = matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes");
        }

        Ok(cfg)
    }

    /// Full chat-completions URL for the configured proxy.
    pub fn completions_url(&self) -> String {
        format!(
            "{}/v1/chat/completions",
            self.proxy_url.trim_end_matches('/')
        )
    }

    /// Validate that `no_cloud` constraints are respected.
    pub fn validate_no_cloud(&self) -> Result<(), LlmError> {
        if self.no_cloud && !is_local_url(&self.proxy_url) {
            return Err(LlmError::Config(
                "no_cloud is enabled but LITELLM_PROXY_URL is not a local address".to_string(),
            ));
        }
        Ok(())
    }
}

fn is_local_url(url: &str) -> bool {
    url.contains("127.0.0.1") || url.contains("localhost") || url.contains("::1")
}

/// OpenAI-compatible chat completion request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
}

/// A single chat message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: Vec<ContentPart>,
}

/// A single content part for a vision-enabled message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text { text: String },
    ImageUrl { image_url: ImageUrl },
}

/// Image URL payload. For inline images this is a data URI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageUrl {
    pub url: String,
}

/// OpenAI-compatible chat completion response.
#[derive(Debug, Clone, Deserialize)]
pub struct ChatCompletionResponse {
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Choice {
    pub message: AssistantMessage,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssistantMessage {
    pub content: Option<String>,
    pub refusal: Option<String>,
}

/// Normalized LLM response.
#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub content: String,
}

/// HTTP client for the LiteLLM proxy.
#[derive(Debug)]
pub struct LlmClient {
    config: LlmConfig,
    client: reqwest::Client,
}

impl LlmClient {
    /// Build a client from configuration.
    pub fn new(config: LlmConfig) -> Result<Self, LlmError> {
        config.validate_no_cloud()?;

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs))
            .build()
            .map_err(|e| LlmError::Config(e.to_string()))?;

        Ok(Self { config, client })
    }

    /// Return the current configuration.
    pub fn config(&self) -> &LlmConfig {
        &self.config
    }

    /// Send a single chat completion request.
    ///
    /// Does not retry; callers should use [`crate::llm::routing::LlmRouter`]
    /// for retry and fallback surfacing.
    pub async fn complete(&self, request: ChatCompletionRequest) -> Result<LlmResponse, LlmError> {
        let response = match self
            .client
            .post(self.config.completions_url())
            .json(&request)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) if e.is_timeout() => return Err(LlmError::Timeout),
            Err(e) => return Err(LlmError::Network(e)),
        };

        let status = response.status();
        if !status.is_success() {
            return Err(LlmError::HttpStatus(status));
        }

        let completion: ChatCompletionResponse = response
            .json()
            .await
            .map_err(|e| LlmError::MalformedResponse(e.to_string()))?;

        let choice =
            completion.choices.into_iter().next().ok_or_else(|| {
                LlmError::MalformedResponse("response has no choices".to_string())
            })?;

        if let Some(refusal) = choice.message.refusal {
            return Err(LlmError::Refusal(refusal));
        }

        let content = choice.message.content.ok_or_else(|| {
            LlmError::MalformedResponse("assistant message has no content".to_string())
        })?;

        Ok(LlmResponse { content })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::post;
    use axum::{body::Body, Router};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use tokio::net::TcpListener;
    use tokio::time::Duration as TokioDuration;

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

    async fn run_slow_mock_server() -> String {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                tokio::time::sleep(TokioDuration::from_secs(10)).await;
                Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from(
                        r#"{"choices":[{"message":{"role":"assistant","content":"pass"}}]}"#,
                    ))
                    .unwrap()
            }),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        format!("http://127.0.0.1:{}", port)
    }

    #[tokio::test]
    async fn timeout_triggers_error() {
        let url = run_slow_mock_server().await;
        let config = LlmConfig {
            proxy_url: url,
            timeout_secs: 1, // Very short timeout to force the error.
            ..Default::default()
        };

        let client = LlmClient::new(config).unwrap();
        let request = ChatCompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
        };

        let err = client.complete(request).await.unwrap_err();
        assert!(
            matches!(err, LlmError::Timeout),
            "expected timeout, got {err}"
        );
    }

    #[tokio::test]
    async fn malformed_response_returns_structured_error() {
        let url = run_mock_server(|_| (200, "not valid json".to_string())).await;
        let config = LlmConfig {
            proxy_url: url,
            ..Default::default()
        };

        let client = LlmClient::new(config).unwrap();
        let request = ChatCompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
        };

        let err = client.complete(request).await.unwrap_err();
        assert!(
            matches!(err, LlmError::MalformedResponse(_)),
            "expected malformed response, got {err}"
        );
    }

    #[tokio::test]
    async fn refusal_is_surfaced() {
        let url = run_mock_server(|_| {
            (
                200,
                r#"{"choices":[{"message":{"role":"assistant","refusal":"I cannot help with this request","content":null}}]}"#.to_string(),
            )
        })
        .await;
        let config = LlmConfig {
            proxy_url: url,
            ..Default::default()
        };

        let client = LlmClient::new(config).unwrap();
        let request = ChatCompletionRequest {
            model: "test-model".to_string(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
        };

        let err = client.complete(request).await.unwrap_err();
        assert!(
            matches!(err, LlmError::Refusal(_)),
            "expected refusal, got {err}"
        );
    }

    #[tokio::test]
    async fn no_cloud_rejects_non_local_proxy() {
        let mut config = LlmConfig::default();
        config.proxy_url = "https://cloud.example.com".to_string();
        config.no_cloud = true;

        let err = LlmClient::new(config).unwrap_err();
        assert!(
            matches!(err, LlmError::Config(_)),
            "expected config error, got {err}"
        );
    }

    #[test]
    fn config_loads_from_env() {
        let vars = [
            ("LITELLM_PROXY_URL", "http://proxy.local:8080"),
            ("LITELLM_MODEL", "custom-model"),
            ("LITELLM_TIMEOUT", "120"),
            ("LITELLM_RETRY_COUNT", "5"),
            ("NO_CLOUD", "true"),
        ];
        for (k, v) in &vars {
            std::env::set_var(k, v);
        }

        let cfg = LlmConfig::from_env().unwrap();
        assert_eq!(cfg.proxy_url, "http://proxy.local:8080");
        assert_eq!(cfg.model, "custom-model");
        assert_eq!(cfg.timeout_secs, 120);
        assert_eq!(cfg.retry_count, 5);
        assert!(cfg.no_cloud);

        for (k, _) in &vars {
            std::env::remove_var(k);
        }
    }
}
