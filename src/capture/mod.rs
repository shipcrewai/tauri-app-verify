//! Hybrid capture engine for Tauri v2 applications.
//!
//! The engine is isolated behind the [`CaptureBackend`] trait so that Windows and Linux
//! backends can be added later without changing downstream consumers (diff engine, LLM
//! prompts, report schema). On macOS the implementation lives in [`webkit`].

use crate::CaptureResult;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub mod webkit;

/// Errors produced by a capture backend.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    /// The target (URL or app bundle) could not be reached.
    #[error("target not reachable: {0}")]
    NotReachable(String),
    /// macOS-specific backend failure.
    #[error("macOS backend error: {0}")]
    MacOS(String),
    /// The current platform has no backend implementation.
    #[error("platform not supported: {0}")]
    NotSupported(String),
    /// Build / compile time failure for the target.
    #[error("compile error: {0}")]
    CompileError(String),
    /// JSON or other parse failure.
    #[error("parse error: {0}")]
    ParseError(String),
    /// Underlying I/O failure.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Trait implemented by platform-specific capture backends.
///
/// `url_or_target` is interpreted by the backend: macOS accepts either an
/// `http://`/`https://` URL or a path to a `.app` bundle.
pub trait CaptureBackend {
    /// Capture a screenshot, DOM tree, and computed styles from `url_or_target`.
    fn capture<'a>(
        &'a self,
        url_or_target: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<CaptureResult, CaptureError>> + Send + 'a>>;
}

/// Return the backend for the current platform.
pub fn current() -> Arc<dyn CaptureBackend + Send + Sync> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(webkit::MacOSCaptureBackend::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Arc::new(UnsupportedBackend)
    }
}

/// Fallback backend for platforms that are not yet supported.
pub struct UnsupportedBackend;

impl CaptureBackend for UnsupportedBackend {
    fn capture<'a>(
        &'a self,
        _url_or_target: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<CaptureResult, CaptureError>> + Send + 'a>> {
        Box::pin(async move {
            Err(CaptureError::NotSupported(
                "capture is only implemented on macOS in this release".to_string(),
            ))
        })
    }
}

/// Parse the JSON DOM tree produced by a backend.
///
/// Backends are expected to emit a stable object tree with at least a
/// `selector` field per node and an optional `children` array.
pub fn parse_dom_selector_tree(json: &str) -> Result<serde_json::Value, CaptureError> {
    serde_json::from_str(json).map_err(|e| CaptureError::ParseError(format!("dom: {e}")))
}

/// Parse the JSON computed-styles map produced by a backend.
///
/// Backends are expected to emit a map from selector string to an object of
/// computed CSS properties.
pub fn parse_computed_styles(json: &str) -> Result<serde_json::Value, CaptureError> {
    serde_json::from_str(json).map_err(|e| CaptureError::ParseError(format!("styles: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dom_json_round_trips() {
        let json = r#"{"selector":"body","children":[{"selector":"div#app"}]}"#;
        let value = parse_dom_selector_tree(json).unwrap();
        assert_eq!(value["selector"], "body");
        assert_eq!(value["children"][0]["selector"], "div#app");
    }

    #[test]
    fn parse_invalid_dom_returns_parse_error() {
        let json = r#"{"selector":"body", invalid"#;
        let err = parse_dom_selector_tree(json).unwrap_err().to_string();
        assert!(err.contains("parse error"));
        assert!(err.contains("dom:"));
    }

    #[test]
    fn parse_styles_json_round_trips() {
        let json = r#"{"body":{"color":"black"},"div#app":{"display":"flex"}}"#;
        let value = parse_computed_styles(json).unwrap();
        assert_eq!(value["body"]["color"], "black");
    }

    #[test]
    fn parse_invalid_styles_returns_parse_error() {
        let json = r#"not json"#;
        let err = parse_computed_styles(json).unwrap_err().to_string();
        assert!(err.contains("parse error"));
        assert!(err.contains("styles:"));
    }

    #[tokio::test]
    #[cfg(target_os = "macos")]
    async fn macos_backend_is_current() {
        let backend = current();
        let err = backend
            .capture("/nonexistent/TotallyFake.app")
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("macOS backend error")
                || msg.contains("Safari remote inspector not reachable"),
            "expected macOS-specific error, got {msg}"
        );
    }

    #[tokio::test]
    #[cfg(not(target_os = "macos"))]
    async fn non_macos_backend_is_unsupported() {
        let backend = current();
        let err = backend.capture("anything").await.unwrap_err();
        assert!(
            matches!(err, CaptureError::NotSupported(_)),
            "expected NotSupported error, got {err:?}"
        );
    }

    #[tokio::test]
    async fn unsupported_backend_returns_not_supported() {
        let backend = UnsupportedBackend;
        let err = backend.capture("anything").await.unwrap_err();
        assert!(err.to_string().contains("platform not supported"));
    }
}
