use schemars::schema_for;
use serde_json::Value;
use tauri_app_verify::report::structured::{
    AiAssessment, AssessmentStatus, Check, Finding, HumanValidation, ProposedFix, ReportError,
    VerifyReport,
};
use tauri_app_verify::verify::diff::DiffResult;

fn generated_schema() -> Value {
    serde_json::to_value(schema_for!(VerifyReport)).unwrap()
}

fn read_committed_schema() -> Value {
    let path = std::path::Path::new("schemas/report.json");
    let content = std::fs::read_to_string(path).unwrap_or_else(|_| "{}".to_string());
    serde_json::from_str(&content).unwrap()
}

fn new_validator(schema: &Value) -> Result<jsonschema::Validator, String> {
    jsonschema::draft202012::new(schema).map_err(|e| e.to_string())
}

fn valid_report() -> VerifyReport {
    VerifyReport {
        assessment_id: "assessment-1".to_string(),
        repo_key: "owner/repo".to_string(),
        task: "Check login button alignment".to_string(),
        status: AssessmentStatus::Pass,
        confidence: 0.95,
        findings: vec![Finding {
            check: Check {
                name: "login_button_visible".to_string(),
                description: "The primary login button should be visible.".to_string(),
                status: AssessmentStatus::Pass,
                details: "Button is present and centered.".to_string(),
            },
            detail: "Login button is visible and centered in the viewport.".to_string(),
        }],
        proposed_fixes: vec![ProposedFix {
            description: "Set text-align: left on the heading.".to_string(),
            file_path: Some("src/styles.css".to_string()),
            code_snippet: Some("h1 { text-align: left; }".to_string()),
        }],
        raw_evidence: serde_json::json!({"screenshot": "base64..."}),
        screenshot_png: vec![0x89, 0x50],
        baseline_diff: Some(DiffResult {
            image_diff_ratio: 0.01,
            dom_drift_summary: "No meaningful drift.".to_string(),
            changed_selectors: vec![],
        }),
    }
}

#[test]
fn complete_report_serializes_and_validates() {
    let report = valid_report();
    report.validate().expect("valid report should pass");

    let value = serde_json::to_value(&report).expect("report should serialize");
    assert!(
        value.get("screenshot_png").is_none(),
        "screenshot should not be serialized"
    );
    assert_eq!(value["status"], "pass");
    assert_eq!(value["confidence"], 0.95);

    let schema = generated_schema();
    let validator = new_validator(&schema).expect("schema should compile");
    validator
        .validate(&value)
        .expect("serialized report should validate against schema");

    let confidence_schema = &schema["properties"]["confidence"];
    assert_eq!(confidence_schema["minimum"], 0.0);
    assert_eq!(confidence_schema["maximum"], 1.0);
}

#[test]
fn missing_required_fields_fail_validation() {
    let mut report = valid_report();
    report.assessment_id = "".to_string();
    let err = report.validate().unwrap_err();
    assert!(
        matches!(err, ReportError::MissingField(_)),
        "expected missing field error, got {err:?}"
    );
    assert!(err.to_string().contains("assessment_id"));

    let mut report = valid_report();
    report.repo_key = "".to_string();
    let err = report.validate().unwrap_err();
    assert!(err.to_string().contains("repo_key"));

    let mut report = valid_report();
    report.task = "".to_string();
    let err = report.validate().unwrap_err();
    assert!(err.to_string().contains("task"));
}

#[test]
fn missing_required_fields_fail_schema_validation() {
    let schema = generated_schema();
    let validator = new_validator(&schema).expect("schema should compile");

    let mut value = serde_json::to_value(valid_report()).unwrap();
    value.as_object_mut().unwrap().remove("assessment_id");
    let result = validator.validate(&value);
    assert!(
        result.is_err(),
        "missing assessment_id should fail schema validation"
    );
}

#[test]
fn confidence_values_outside_bounds_fail_validation() {
    let mut report = valid_report();
    report.confidence = 1.1;
    let err = report.validate().unwrap_err();
    assert!(
        matches!(err, ReportError::InvalidConfidence(_)),
        "expected invalid confidence error, got {err:?}"
    );

    let mut report = valid_report();
    report.confidence = -0.01;
    let err = report.validate().unwrap_err();
    assert!(matches!(err, ReportError::InvalidConfidence(_)));
}

#[test]
fn confidence_values_outside_bounds_fail_schema_validation() {
    let schema = generated_schema();
    let validator = new_validator(&schema).expect("schema should compile");

    let mut value = serde_json::to_value(valid_report()).unwrap();
    value["confidence"] = Value::from(1.1);
    let result = validator.validate(&value);
    assert!(
        result.is_err(),
        "confidence > 1 should fail schema validation"
    );

    let mut value = serde_json::to_value(valid_report()).unwrap();
    value["confidence"] = Value::from(-0.1);
    let result = validator.validate(&value);
    assert!(
        result.is_err(),
        "confidence < 0 should fail schema validation"
    );
}

#[test]
fn invalid_enum_strings_fail_validation() {
    let json = r#"{"status":"unknown","confidence":0.5}"#;
    let result = serde_json::from_str::<AiAssessment>(json);
    assert!(
        result.is_err(),
        "unknown assessment status should fail deserialization"
    );

    let json = r#"{"assessment_id":"id","repo_key":"repo","task":"task","status":"unknown","confidence":0.5}"#;
    let result = serde_json::from_str::<VerifyReport>(json);
    assert!(
        result.is_err(),
        "unknown status should fail VerifyReport deserialization"
    );
}

#[test]
fn invalid_enum_strings_fail_schema_validation() {
    let schema = generated_schema();
    let validator = new_validator(&schema).expect("schema should compile");

    let mut value = serde_json::to_value(valid_report()).unwrap();
    value["status"] = Value::from("unknown");
    let result = validator.validate(&value);
    assert!(
        result.is_err(),
        "unknown status should fail schema validation"
    );
}

#[test]
fn human_validation_requires_fields() {
    let valid = HumanValidation {
        assessment_id: "id".to_string(),
        actor: "user".to_string(),
        action: "approve".to_string(),
        comment: Some("lgtm".to_string()),
        timestamp: chrono::Utc::now(),
    };
    valid
        .validate()
        .expect("valid human validation should pass");

    let mut invalid = valid.clone();
    invalid.actor = "".to_string();
    let err = invalid.validate().unwrap_err();
    assert!(err.to_string().contains("actor"));
}

#[test]
fn committed_schema_matches_generated() {
    let generated = generated_schema();
    let committed = read_committed_schema();
    assert_eq!(
        generated, committed,
        "committed schemas/report.json does not match the schema generated from the Rust types"
    );
}

#[test]
#[ignore = "run UPDATE_SCHEMA=1 cargo test --test report_schema_test update_schema -- --ignored to regenerate schemas/report.json"]
fn update_schema() {
    if std::env::var("UPDATE_SCHEMA").is_ok() {
        std::fs::create_dir_all("schemas").unwrap();
        let schema = schemars::schema_for!(VerifyReport);
        let json = serde_json::to_string_pretty(&schema).expect("schema should serialize");
        std::fs::write("schemas/report.json", json).expect("failed to write schemas/report.json");
    } else {
        eprintln!("Set UPDATE_SCHEMA=1 to regenerate schemas/report.json");
    }
}
