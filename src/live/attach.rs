use crate::live::error::LiveError;
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

static EVAL_ID: AtomicU64 = AtomicU64::new(1);

/// A live connection to a WebKit remote inspector page.
pub struct LiveSession {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

/// Trait abstracting JS evaluation so callers and tests can inject a fake
/// evaluator without owning a real WebSocket.
pub trait LiveEvaluator {
    /// Evaluate `expression` in the target webview and return the raw
    /// `result.result` JSON value from the inspector.
    #[allow(clippy::manual_async_fn)]
    fn evaluate<'a>(
        &'a mut self,
        expression: &'a str,
    ) -> impl Future<Output = Result<Value, LiveError>> + Send + 'a;
}

impl LiveEvaluator for LiveSession {
    #[allow(clippy::manual_async_fn)]
    fn evaluate<'a>(
        &'a mut self,
        expression: &'a str,
    ) -> impl Future<Output = Result<Value, LiveError>> + Send + 'a {
        async move {
            let id = EVAL_ID.fetch_add(1, Ordering::Relaxed);
            let request = serde_json::json!({
                "id": id,
                "method": "Runtime.evaluate",
                "params": { "expression": expression, "returnByValue": true }
            });
            let text =
                serde_json::to_string(&request).map_err(|e| LiveError::Evaluate(e.to_string()))?;
            self.ws
                .send(Message::Text(text.into()))
                .await
                .map_err(LiveError::WebSocket)?;

            while let Some(msg) = self.ws.next().await {
                let msg = msg.map_err(LiveError::WebSocket)?;
                if let Message::Text(text) = msg {
                    let value: Value =
                        serde_json::from_str(&text).map_err(LiveError::InspectorParse)?;
                    if value.get("id").and_then(|v| v.as_u64()) == Some(id) {
                        if let Some(result) = value.get("result").and_then(|r| r.get("result")) {
                            return Ok(result.clone());
                        }
                        if let Some(error) = value.get("error") {
                            return Err(LiveError::Evaluate(error.to_string()));
                        }
                        return Ok(value);
                    }
                }
            }
            Err(LiveError::Evaluate(
                "inspector closed before response".to_string(),
            ))
        }
    }
}

impl LiveSession {
    /// Connect to a Safari remote inspector page over WebSocket.
    pub async fn connect(ws_url: &str) -> Result<Self, LiveError> {
        let (ws, _) = connect_async(ws_url).await?;
        Ok(Self { ws })
    }

    /// Capture a serialized DOM selector tree.
    pub async fn capture_dom(&mut self) -> Result<String, LiveError> {
        let result = self.evaluate(DOM_SCRIPT).await?;
        serde_json::to_string(&result).map_err(|e| LiveError::Evaluate(e.to_string()))
    }

    /// Capture a map of computed styles for every element.
    pub async fn capture_styles(&mut self) -> Result<String, LiveError> {
        let result = self.evaluate(STYLES_SCRIPT).await?;
        serde_json::to_string(&result).map_err(|e| LiveError::Evaluate(e.to_string()))
    }

    /// Close the WebSocket connection cleanly.
    pub async fn close(mut self) -> Result<(), LiveError> {
        self.ws.close(None).await?;
        Ok(())
    }
}

const DOM_SCRIPT: &str = r#"
(function build(el) {
    var sel = el.tagName.toLowerCase();
    if (el.id) sel += '#' + el.id;
    if (el.className) {
        var classes = el.className.split(' ').filter(Boolean);
        if (classes.length) sel += '.' + classes.join('.');
    }
    return { selector: sel, children: Array.from(el.children).map(build) };
})(document.documentElement)
"#;

const STYLES_SCRIPT: &str = r#"
(function() {
    var styles = {};
    document.querySelectorAll('*').forEach(function(el) {
        var sel = el.tagName.toLowerCase();
        if (el.id) sel += '#' + el.id;
        if (el.className) {
            var classes = el.className.split(' ').filter(Boolean);
            if (classes.length) sel += '.' + classes.join('.');
        }
        var cs = window.getComputedStyle(el);
        styles[sel] = {
            color: cs.color,
            backgroundColor: cs.backgroundColor,
            fontSize: cs.fontSize
        };
    });
    return styles;
})()
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    async fn run_mock_ws_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();
            while let Some(Ok(msg)) = ws.next().await {
                if let Message::Text(text) = msg {
                    let req: Value = serde_json::from_str(&text).unwrap();
                    let id = req["id"].as_u64().unwrap();
                    let response = serde_json::json!({
                        "id": id,
                        "result": {
                            "result": {
                                "type": "string",
                                "value": "hello from inspector"
                            }
                        }
                    });
                    ws.send(Message::Text(response.to_string().into()))
                        .await
                        .unwrap();
                }
            }
        });
        format!("ws://127.0.0.1:{port}")
    }

    #[tokio::test]
    async fn evaluate_sends_and_receives_runtime_evaluate() {
        let url = run_mock_ws_server().await;
        let mut session = LiveSession::connect(&url).await.unwrap();
        let result = session.evaluate("1 + 1").await.unwrap();
        assert_eq!(result["value"], "hello from inspector");
    }

    #[tokio::test]
    async fn capture_dom_serializes_result() {
        let url = run_mock_ws_server().await;
        let mut session = LiveSession::connect(&url).await.unwrap();
        let dom = session.capture_dom().await.unwrap();
        assert!(dom.contains("hello from inspector"));
    }

    #[tokio::test]
    async fn close_does_not_panic() {
        let url = run_mock_ws_server().await;
        let session = LiveSession::connect(&url).await.unwrap();
        session.close().await.unwrap();
    }
}
