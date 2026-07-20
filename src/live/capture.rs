use crate::capture::webkit::capture_screen_png;
use crate::live::error::LiveError;

/// Capture a full-screen screenshot using the platform backend.
///
/// On macOS this delegates to the existing WebKit capture backend, which uses
/// `CGWindowListCreateImage` to grab the screen. On other platforms it returns
/// an unsupported-platform error.
pub async fn capture_screenshot() -> Result<Vec<u8>, LiveError> {
    tokio::task::spawn_blocking(capture_screen_png)
        .await
        .map_err(|e| LiveError::Screenshot(e.to_string()))?
        .map_err(LiveError::Capture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn screenshot_result_has_reasonable_outcome() {
        match capture_screenshot().await {
            Ok(png) => {
                // On macOS we should get a non-empty PNG.
                assert!(!png.is_empty());
            }
            Err(LiveError::Capture(crate::capture::CaptureError::NotSupported(_)))
            | Err(LiveError::Capture(crate::capture::CaptureError::MacOS(_))) => {
                // Expected on non-macOS platforms or when AppKit is not loaded.
            }
            Err(e) => panic!("unexpected screenshot error: {e}"),
        }
    }
}
