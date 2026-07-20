use crate::CaptureResult;
use image::{DynamicImage, Rgba};
use schemars::JsonSchema;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct DiffResult {
    pub image_diff_ratio: f64,
    pub dom_drift_summary: String,
    pub changed_selectors: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DiffError {
    #[error("image decode error: {0}")]
    Image(String),
    #[error("json parse error: {0}")]
    Json(String),
}

fn decode_png(bytes: &[u8]) -> Result<DynamicImage, DiffError> {
    image::load_from_memory(bytes).map_err(|e| DiffError::Image(e.to_string()))
}

fn image_diff_ratio(current: &DynamicImage, baseline: &DynamicImage) -> f64 {
    let width = current.width().min(baseline.width());
    let height = current.height().min(baseline.height());

    if width == 0 || height == 0 {
        return 1.0;
    }

    let current = current.to_rgba8();
    let baseline = baseline.to_rgba8();

    let mut diff_pixels = 0u64;
    for y in 0..height {
        for x in 0..width {
            let c: Rgba<u8> = *current.get_pixel(x, y);
            let b: Rgba<u8> = *baseline.get_pixel(x, y);
            if c.0 != b.0 {
                diff_pixels += 1;
            }
        }
    }

    let _total_pixels = (current.width() as u64) * (current.height() as u64);
    let max_pixels = (current.width() as u64).max(baseline.width() as u64)
        * (current.height() as u64).max(baseline.height() as u64);

    if max_pixels == 0 {
        return 0.0;
    }

    let diff = diff_pixels as f64 / max_pixels as f64;
    diff.clamp(0.0, 1.0)
}

fn index_dom_by_selector(value: &Value, index: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(selector)) = map.get("selector") {
                index.insert(selector.clone(), value.clone());
            }
            for v in map.values() {
                index_dom_by_selector(v, index);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                index_dom_by_selector(v, index);
            }
        }
        _ => {}
    }
}

fn diff_dom_values(
    current: &Value,
    baseline: &Value,
) -> Result<(BTreeSet<String>, BTreeSet<String>), DiffError> {
    let mut current_index = BTreeMap::new();
    let mut baseline_index = BTreeMap::new();
    index_dom_by_selector(current, &mut current_index);
    index_dom_by_selector(baseline, &mut baseline_index);

    let mut changed = BTreeSet::new();
    let mut all_affected = BTreeSet::new();

    for (selector, value) in &current_index {
        all_affected.insert(selector.clone());
        match baseline_index.get(selector) {
            Some(base_value) if value != base_value => {
                changed.insert(selector.clone());
            }
            None => {
                changed.insert(selector.clone());
            }
            _ => {}
        }
    }

    for selector in baseline_index.keys() {
        all_affected.insert(selector.clone());
        if !current_index.contains_key(selector) {
            changed.insert(selector.clone());
        }
    }

    Ok((changed, all_affected))
}

fn diff_styles(
    current: &str,
    baseline: &str,
) -> Result<(BTreeSet<String>, BTreeSet<String>), DiffError> {
    let current: Value =
        serde_json::from_str(current).map_err(|e| DiffError::Json(e.to_string()))?;
    let baseline: Value =
        serde_json::from_str(baseline).map_err(|e| DiffError::Json(e.to_string()))?;

    let mut changed = BTreeSet::new();

    let current_map = match current {
        Value::Object(m) => m,
        _ => return Ok((changed, BTreeSet::new())),
    };
    let baseline_map = match baseline {
        Value::Object(m) => m,
        _ => return Ok((changed, BTreeSet::new())),
    };

    for (key, value) in &current_map {
        match baseline_map.get(key) {
            Some(base_value) if value != base_value => {
                changed.insert(key.clone());
            }
            None => {
                changed.insert(key.clone());
            }
            _ => {}
        }
    }

    for key in baseline_map.keys() {
        if !current_map.contains_key(key) {
            changed.insert(key.clone());
        }
    }

    let all: BTreeSet<String> = current_map
        .keys()
        .chain(baseline_map.keys())
        .cloned()
        .collect();
    Ok((changed, all))
}

pub fn diff_capture_against_baseline(
    current: &CaptureResult,
    baseline: &CaptureResult,
) -> Result<DiffResult, DiffError> {
    let current_img = decode_png(&current.screenshot_png)?;
    let baseline_img = decode_png(&baseline.screenshot_png)?;
    let image_diff_ratio = image_diff_ratio(&current_img, &baseline_img);

    let current_dom: Value =
        serde_json::from_str(&current.dom_json).map_err(|e| DiffError::Json(e.to_string()))?;
    let baseline_dom: Value =
        serde_json::from_str(&baseline.dom_json).map_err(|e| DiffError::Json(e.to_string()))?;
    let (dom_changed, dom_affected) = diff_dom_values(&current_dom, &baseline_dom)?;

    let (styles_changed, styles_affected) =
        diff_styles(&current.styles_json, &baseline.styles_json)?;

    let mut changed_selectors: Vec<String> = dom_changed
        .union(&styles_changed.iter().cloned().collect::<BTreeSet<_>>())
        .cloned()
        .collect();
    changed_selectors.sort();

    let mut summary_parts = Vec::new();
    if image_diff_ratio > 0.0 {
        summary_parts.push(format!("image diff ratio: {:.4}", image_diff_ratio));
    } else {
        summary_parts.push("screenshots identical".to_string());
    }

    if !dom_changed.is_empty() {
        summary_parts.push(format!(
            "{} of {} DOM selectors changed",
            dom_changed.len(),
            dom_affected.len()
        ));
    } else if dom_affected.is_empty() {
        summary_parts.push("DOM empty or unparseable".to_string());
    } else {
        summary_parts.push(format!("{} DOM selectors stable", dom_affected.len()));
    }

    if !styles_changed.is_empty() {
        summary_parts.push(format!(
            "{} of {} style entries changed",
            styles_changed.len(),
            styles_affected.len()
        ));
    } else if !styles_affected.is_empty() {
        summary_parts.push(format!("{} style entries stable", styles_affected.len()));
    }

    let dom_drift_summary = summary_parts.join("; ");

    Ok(DiffResult {
        image_diff_ratio,
        dom_drift_summary,
        changed_selectors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn encode_png(img: &DynamicImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
        bytes
    }

    fn solid_capture(color: Rgba<u8>) -> CaptureResult {
        let img = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(16, 16, color));
        CaptureResult {
            screenshot_png: encode_png(&img),
            dom_json: r#"{"selector":"body","children":[{"selector":"div"}]}"#.to_string(),
            styles_json: r#"{"body":{"color":"black"}}"#.to_string(),
        }
    }

    #[test]
    fn identical_screenshots_report_zero_diff() {
        let capture = solid_capture(Rgba([0, 0, 0, 255]));
        let baseline = capture.clone();

        let diff = diff_capture_against_baseline(&capture, &baseline).unwrap();
        assert_eq!(diff.image_diff_ratio, 0.0);
        assert!(diff.dom_drift_summary.contains("identical"));
        assert!(diff.changed_selectors.is_empty());
    }

    #[test]
    fn changed_screenshot_reports_non_zero_diff() {
        let current = solid_capture(Rgba([0, 0, 0, 255]));
        let mut baseline = solid_capture(Rgba([0, 0, 0, 255]));
        baseline.styles_json = r#"{"body":{"color":"white"}}"#.to_string();
        baseline.screenshot_png = {
            let img = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(
                16,
                16,
                Rgba([255, 255, 255, 255]),
            ));
            encode_png(&img)
        };

        let diff = diff_capture_against_baseline(&current, &baseline).unwrap();
        assert!(diff.image_diff_ratio > 0.0);
        assert!(diff.image_diff_ratio <= 1.0);
        assert!(diff.dom_drift_summary.contains("image diff ratio"));
        assert!(diff.changed_selectors.iter().any(|s| s == "body"));
    }

    #[test]
    fn dom_drift_detects_changed_selector() {
        let mut current = solid_capture(Rgba([0, 0, 0, 255]));
        current.dom_json = r#"{"selector":"body","children":[{"selector":"div"}]}"#.to_string();
        current.styles_json = r#"{"body":{"color":"black"}}"#.to_string();
        let mut baseline = current.clone();
        baseline.dom_json = r#"{"selector":"body","children":[{"selector":"span"}]}"#.to_string();

        let diff = diff_capture_against_baseline(&current, &baseline).unwrap();
        assert!(diff.changed_selectors.iter().any(|s| s == "body"));
        assert!(diff.dom_drift_summary.contains("DOM selectors changed"));
    }
}
