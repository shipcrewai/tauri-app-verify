use crate::llm::client::{ChatCompletionRequest, ChatMessage, ContentPart, ImageUrl};
use base64::Engine as _;

/// Builder for an OpenAI-compatible vision chat completion prompt.
///
/// The prompt includes the task description as text, a base64-encoded PNG
/// screenshot as an image URL, and optional DOM/style hints as additional
/// text context.
#[derive(Debug, Clone)]
pub struct VisionPrompt {
    pub task: String,
    pub screenshot_png: Vec<u8>,
    pub dom_json: Option<String>,
    pub styles_json: Option<String>,
}

impl VisionPrompt {
    /// Create a new prompt with a task description and raw PNG bytes.
    pub fn new(task: impl Into<String>, screenshot_png: Vec<u8>) -> Self {
        Self {
            task: task.into(),
            screenshot_png,
            dom_json: None,
            styles_json: None,
        }
    }

    /// Attach optional DOM JSON as a hint.
    pub fn with_dom(mut self, dom_json: impl Into<String>) -> Self {
        self.dom_json = Some(dom_json.into());
        self
    }

    /// Attach optional computed-style JSON as a hint.
    pub fn with_styles(mut self, styles_json: impl Into<String>) -> Self {
        self.styles_json = Some(styles_json.into());
        self
    }

    /// Build the OpenAI-compatible request payload.
    pub fn build(self, model: impl Into<String>) -> ChatCompletionRequest {
        let base64_image = base64::engine::general_purpose::STANDARD.encode(&self.screenshot_png);
        let image_url = format!("data:image/png;base64,{}", base64_image);

        let mut text = self.task;
        if let Some(dom) = self.dom_json {
            text.push_str("\n\nDOM hints:\n");
            text.push_str(&dom);
        }
        if let Some(styles) = self.styles_json {
            text.push_str("\n\nComputed style hints:\n");
            text.push_str(&styles);
        }

        ChatCompletionRequest {
            model: model.into(),
            messages: vec![ChatMessage {
                role: "user".to_string(),
                content: vec![
                    ContentPart::Text { text },
                    ContentPart::ImageUrl {
                        image_url: ImageUrl { url: image_url },
                    },
                ],
            }],
        }
    }

    /// Convenience method that builds the request and also returns the
    /// base64 image data URI for inspection/tests.
    pub fn build_with_image_preview(
        self,
        model: impl Into<String>,
    ) -> (ChatCompletionRequest, String) {
        let base64_image = base64::engine::general_purpose::STANDARD.encode(&self.screenshot_png);
        let image_url = format!("data:image/png;base64,{}", base64_image);
        let request = self.build(model);
        (request, image_url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_png() -> Vec<u8> {
        // A minimal PNG is not required; the encoder only cares about raw bytes.
        vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    }

    #[test]
    fn prompt_contains_base64_screenshot() {
        let prompt = VisionPrompt::new("Verify the login button is visible.", dummy_png());
        let (request, image_url) = prompt.build_with_image_preview("ollama/llama3.2-vision");

        assert!(image_url.starts_with("data:image/png;base64,"));
        // Ensure the encoded payload is non-empty and valid base64.
        let encoded = image_url.strip_prefix("data:image/png;base64,").unwrap();
        assert!(!encoded.is_empty());
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("image_url should contain valid base64");

        // Verify the request includes the image content part.
        let message = request.messages.into_iter().next().unwrap();
        let has_image = message
            .content
            .iter()
            .any(|part| matches!(part, ContentPart::ImageUrl { .. }));
        assert!(
            has_image,
            "request should contain an image_url content part"
        );
    }

    #[test]
    fn prompt_includes_task_and_hints() {
        let prompt = VisionPrompt::new("Check alignment.", dummy_png())
            .with_dom(r#"{"tag":"button"}"#)
            .with_styles(r#"{"color":"red"}"#);
        let request = prompt.build("test-model");

        let message = request.messages.into_iter().next().unwrap();
        let text_part = message
            .content
            .iter()
            .find_map(|part| match part {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .expect("prompt should contain a text part");

        assert!(text_part.contains("Check alignment."));
        assert!(text_part.contains("DOM hints:"));
        assert!(text_part.contains("Computed style hints:"));
        assert!(text_part.contains(r#"{"tag":"button"}"#));
        assert!(text_part.contains(r#"{"color":"red"}"#));
    }

    #[test]
    fn model_name_is_forwarded() {
        let request = VisionPrompt::new("task", dummy_png()).build("custom/model");
        assert_eq!(request.model, "custom/model");
    }
}
