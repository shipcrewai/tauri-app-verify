use crate::live::attach::LiveEvaluator;
use crate::live::error::LiveError;
use serde_json::Value;
use std::time::{Duration, Instant};

const DOM_HASH_SCRIPT: &str = r#"
(function() {
    var s = document.documentElement.outerHTML;
    var h = 0;
    for (var i = 0; i < s.length; i++) {
        h = ((h << 5) - h) + s.charCodeAt(i);
        h |= 0;
    }
    return h.toString();
})()
"#;

/// Watch a live session for DOM changes and return once a change has been
/// detected and has remained stable for `debounce_ms`.
///
/// This implementation uses a lightweight poll fallback: it repeatedly
/// evaluates a hash of `document.documentElement.outerHTML`. If the target
/// app supports it, a `MutationObserver` could be injected instead, but the
/// poll approach is stateless and works across all WebKit inspector targets.
pub async fn watch_for_changes<E: LiveEvaluator>(
    evaluator: &mut E,
    debounce_ms: u64,
    timeout_ms: Option<u64>,
) -> Result<(), LiveError> {
    let initial = evaluate_hash(evaluator).await?;
    let start = Instant::now();
    let poll_interval = (debounce_ms / 4).clamp(50, 500);
    let mut last_changed: Option<Instant> = None;

    loop {
        if let Some(timeout) = timeout_ms {
            if start.elapsed().as_millis() as u64 >= timeout {
                return Err(LiveError::WatchTimeout(timeout));
            }
        }

        tokio::time::sleep(Duration::from_millis(poll_interval)).await;
        let current = evaluate_hash(evaluator).await?;
        if current != initial {
            let now = Instant::now();
            match last_changed {
                Some(t) if now.duration_since(t).as_millis() as u64 >= debounce_ms => {
                    return Ok(());
                }
                None => {
                    last_changed = Some(now);
                }
                _ => {}
            }
        } else {
            last_changed = None;
        }
    }
}

async fn evaluate_hash<E: LiveEvaluator>(evaluator: &mut E) -> Result<String, LiveError> {
    let value = evaluator.evaluate(DOM_HASH_SCRIPT).await?;
    match value {
        Value::String(s) => Ok(s),
        _ => Err(LiveError::Evaluate(
            "hash script did not return a string".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::future::Future;

    struct MockEvaluator {
        responses: Vec<String>,
        index: std::sync::atomic::AtomicUsize,
    }

    impl MockEvaluator {
        fn new(responses: Vec<&str>) -> Self {
            Self {
                responses: responses.into_iter().map(|s| s.to_string()).collect(),
                index: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    impl LiveEvaluator for MockEvaluator {
        #[allow(clippy::manual_async_fn)]
        fn evaluate<'a>(
            &'a mut self,
            _expression: &'a str,
        ) -> impl Future<Output = Result<Value, LiveError>> + Send + 'a {
            async move {
                let idx = self.index.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let s = self
                    .responses
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| "stable".to_string());
                Ok(Value::String(s))
            }
        }
    }

    #[tokio::test]
    async fn watch_for_changes_returns_after_debounce() {
        // hash stays stable, then changes, then stays stable for the debounce window.
        let mut eval = MockEvaluator::new(vec![
            "1", // initial
            "1", // poll
            "2", // change
            "2", // still changed
            "2", // stable long enough
        ]);
        watch_for_changes(&mut eval, 200, Some(5_000))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn watch_for_changes_ignores_brief_flapping() {
        // hash changes but returns to original before the debounce window expires.
        let mut eval = MockEvaluator::new(vec!["1", "1", "2", "2", "1", "1", "1"]);
        let result = watch_for_changes(&mut eval, 300, Some(500)).await;
        assert!(matches!(result, Err(LiveError::WatchTimeout(500))));
    }
}
