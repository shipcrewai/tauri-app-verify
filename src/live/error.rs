use thiserror::Error;

/// Errors that can occur during live discovery, attach, and watch.
#[derive(Debug, Error)]
pub enum LiveError {
    /// No running dev server could be found for the target repo.
    #[error("no dev server found for {repo_key}: {message}")]
    NoDevServer { repo_key: String, message: String },

    /// The inspector HTTP request failed.
    #[error("inspector request failed: {0}")]
    InspectorRequest(#[from] reqwest::Error),

    /// The inspector response could not be parsed.
    #[error("inspector parse error: {0}")]
    InspectorParse(#[from] serde_json::Error),

    /// The WebSocket connection to the inspector failed.
    #[error("webSocket error: {0}")]
    WebSocket(#[from] tokio_tungstenite::tungstenite::Error),

    /// A `Runtime.evaluate` call returned an error or malformed response.
    #[error("evaluate error: {0}")]
    Evaluate(String),

    /// An I/O error occurred.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Capturing a screenshot failed.
    #[error("screenshot error: {0}")]
    Screenshot(String),

    /// Watching for DOM changes timed out.
    #[error("watch timeout after {0}ms")]
    WatchTimeout(u64),

    /// The platform capture backend returned an error.
    #[error("capture backend error: {0}")]
    Capture(#[from] crate::capture::CaptureError),
}
