use image::{DynamicImage, ImageBuffer, Rgba};
use tauri_app_verify::tools::capture_baseline::capture_baseline;
use tauri_app_verify::verify::diff::diff_capture_against_baseline;
use tauri_app_verify::{BaselineConfig, CaptureResult};

fn encode_png(img: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .unwrap();
    bytes
}

fn capture(color: Rgba<u8>, dom: &str) -> CaptureResult {
    let img = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(8, 8, color));
    CaptureResult {
        screenshot_png: encode_png(&img),
        dom_json: dom.to_string(),
        styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
    }
}

#[tokio::test]
async fn integration_baseline_capture_and_diff() {
    let dir = tempfile::tempdir().unwrap();
    let config = BaselineConfig {
        baseline_dir: dir.path().to_path_buf(),
        retention_days: 30,
    };

    let baseline = capture(Rgba([0, 0, 0, 255]), r#"{"selector":"body"}"#);
    capture_baseline(
        "integration/repo".to_string(),
        "home".to_string(),
        baseline.clone(),
        &config,
    )
    .await
    .unwrap();

    // Identical comparison should report zero diff.
    let diff = diff_capture_against_baseline(&baseline, &baseline).unwrap();
    assert_eq!(diff.image_diff_ratio, 0.0);
    assert!(diff.changed_selectors.is_empty());

    // Changed screenshot and DOM should report non-zero diff and selectors.
    let current = capture(Rgba([255, 0, 0, 255]), r#"{"selector":"main"}"#);
    let diff = diff_capture_against_baseline(&current, &baseline).unwrap();
    assert!(diff.image_diff_ratio > 0.0);
    assert!(diff.dom_drift_summary.contains("DOM selectors changed"));
}

#[test]
fn default_baseline_dir_is_under_cache() {
    let dir = tauri_app_verify::default_baseline_dir();
    assert!(dir
        .components()
        .any(|c| c.as_os_str() == "tauri-app-verify"));
    assert!(dir.components().any(|c| c.as_os_str() == "baselines"));
}
