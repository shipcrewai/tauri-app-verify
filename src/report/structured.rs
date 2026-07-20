use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// High-level outcome of a verification assessment.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentStatus {
    Pass,
    NeedsReview,
    Fail,
}

/// A single verification check performed by the AI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct Check {
    pub name: String,
    pub description: String,
    pub status: AssessmentStatus,
    pub details: String,
}

/// A finding is a check result with additional human-readable detail.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct Finding {
    pub check: Check,
    pub detail: String,
}

/// A proposed fix surfaced by the AI assessment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct ProposedFix {
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_snippet: Option<String>,
}

/// Raw AI assessment produced by the vision model.
///
/// The model is asked to return JSON matching this shape.  Fields are
/// defaulted where possible so that a minimally valid response still parses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct AiAssessment {
    pub status: AssessmentStatus,
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 1.0))]
    pub confidence: f64,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub proposed_fixes: Vec<ProposedFix>,
    #[serde(default)]
    pub raw_evidence: serde_json::Value,
}

/// Complete machine-readable verification report, including the raw
/// screenshot, baseline diff, and the AI assessment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct VerifyReport {
    pub assessment_id: String,
    pub repo_key: String,
    pub task: String,
    pub status: AssessmentStatus,
    #[schemars(range(min = 0.0, max = 1.0))]
    pub confidence: f64,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub proposed_fixes: Vec<ProposedFix>,
    #[serde(default)]
    pub raw_evidence: serde_json::Value,
    #[serde(skip)]
    #[schemars(skip)]
    pub screenshot_png: Vec<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_diff: Option<crate::verify::diff::DiffResult>,
}

/// Record of a human action on an assessment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct HumanValidation {
    pub assessment_id: String,
    pub actor: String,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Validation and parsing errors for the structured report schema.
#[derive(Debug, Error)]
pub enum ReportError {
    #[error("confidence must be between 0 and 1, got {0}")]
    InvalidConfidence(f64),
    #[error("invalid assessment status: {0}")]
    InvalidStatus(String),
    #[error("missing required field: {0}")]
    MissingField(String),
    #[error("parse error: {0}")]
    Parse(#[from] serde_json::Error),
}

fn require_nonempty(value: &str, field: &str) -> Result<(), ReportError> {
    if value.trim().is_empty() {
        Err(ReportError::MissingField(field.to_string()))
    } else {
        Ok(())
    }
}

fn validate_confidence(confidence: f64) -> Result<(), ReportError> {
    if confidence.is_nan() || confidence < 0.0 || confidence > 1.0 {
        Err(ReportError::InvalidConfidence(confidence))
    } else {
        Ok(())
    }
}

impl AssessmentStatus {
    /// Return the snake_case string used during serialization.
    pub fn as_str(&self) -> &'static str {
        match self {
            AssessmentStatus::Pass => "pass",
            AssessmentStatus::NeedsReview => "needs_review",
            AssessmentStatus::Fail => "fail",
        }
    }
}

impl Check {
    /// Validate that all required fields are non-empty.
    pub fn validate(&self) -> Result<(), ReportError> {
        require_nonempty(&self.name, "check.name")?;
        require_nonempty(&self.description, "check.description")?;
        require_nonempty(&self.details, "check.details")?;
        Ok(())
    }
}

impl Finding {
    /// Validate the nested check and required detail field.
    pub fn validate(&self) -> Result<(), ReportError> {
        self.check.validate()?;
        require_nonempty(&self.detail, "finding.detail")?;
        Ok(())
    }
}

impl ProposedFix {
    /// Validate that the description is non-empty.
    pub fn validate(&self) -> Result<(), ReportError> {
        require_nonempty(&self.description, "proposed_fix.description")?;
        Ok(())
    }
}

impl AiAssessment {
    /// Clamp confidence to the [0, 1] interval and validate basic invariants.
    pub fn normalize(&mut self) -> Result<(), ReportError> {
        if self.confidence.is_nan() {
            return Err(ReportError::InvalidConfidence(self.confidence));
        }
        self.confidence = self.confidence.clamp(0.0, 1.0);
        Ok(())
    }

    /// Validate confidence bounds and recursively validate findings/fixes.
    pub fn validate(&self) -> Result<(), ReportError> {
        validate_confidence(self.confidence)?;
        for finding in &self.findings {
            finding.validate()?;
        }
        for fix in &self.proposed_fixes {
            fix.validate()?;
        }
        Ok(())
    }
}

impl VerifyReport {
    /// Validate all required fields, confidence bounds, enum values, and nested items.
    pub fn validate(&self) -> Result<(), ReportError> {
        require_nonempty(&self.assessment_id, "assessment_id")?;
        require_nonempty(&self.repo_key, "repo_key")?;
        require_nonempty(&self.task, "task")?;
        validate_confidence(self.confidence)?;
        for finding in &self.findings {
            finding.validate()?;
        }
        for fix in &self.proposed_fixes {
            fix.validate()?;
        }
        Ok(())
    }
}

impl HumanValidation {
    /// Validate all required fields.
    pub fn validate(&self) -> Result<(), ReportError> {
        require_nonempty(&self.assessment_id, "assessment_id")?;
        require_nonempty(&self.actor, "actor")?;
        require_nonempty(&self.action, "action")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assessment_status_round_trips() {
        let statuses = [
            (AssessmentStatus::Pass, "pass"),
            (AssessmentStatus::NeedsReview, "needs_review"),
            (AssessmentStatus::Fail, "fail"),
        ];
        for (status, expected) in statuses {
            let serialized = serde_json::to_string(&status).unwrap();
            assert_eq!(serialized, format!("\"{}\"", expected));
            let deserialized: AssessmentStatus = serde_json::from_str(&serialized).unwrap();
            assert_eq!(deserialized, status);
        }
    }

    #[test]
    fn invalid_status_rejects_unknown_string() {
        let err = serde_json::from_str::<AssessmentStatus>("\"unknown\"").unwrap_err();
        assert!(err.to_string().contains("unknown variant"));
    }

    #[test]
    fn ai_assessment_clamps_confidence() {
        let mut assessment = AiAssessment {
            status: AssessmentStatus::Pass,
            confidence: 1.5,
            findings: vec![],
            proposed_fixes: vec![],
            raw_evidence: serde_json::Value::Null,
        };
        assessment.normalize().unwrap();
        assert_eq!(assessment.confidence, 1.0);

        assessment.confidence = -0.3;
        assessment.normalize().unwrap();
        assert_eq!(assessment.confidence, 0.0);
    }

    #[test]
    fn ai_assessment_defaults_optional_fields() {
        let json = r#"{"status":"pass"}"#;
        let assessment: AiAssessment = serde_json::from_str(json).unwrap();
        assert_eq!(assessment.status, AssessmentStatus::Pass);
        assert_eq!(assessment.confidence, 0.0);
        assert!(assessment.findings.is_empty());
        assert!(assessment.proposed_fixes.is_empty());
        assert!(assessment.raw_evidence.is_null());
    }

    #[test]
    fn verify_report_serializes_without_screenshot() {
        let report = VerifyReport {
            assessment_id: "id".to_string(),
            repo_key: "repo".to_string(),
            task: "task".to_string(),
            status: AssessmentStatus::Pass,
            confidence: 0.95,
            findings: vec![],
            proposed_fixes: vec![],
            raw_evidence: serde_json::Value::Null,
            screenshot_png: vec![1, 2, 3],
            baseline_diff: None,
        };
        let value = serde_json::to_value(&report).unwrap();
        assert!(value.get("screenshot_png").is_none());
        assert_eq!(value["status"], "pass");
        assert_eq!(value["confidence"], 0.95);
    }

    #[test]
    fn human_validation_round_trips() {
        let validation = HumanValidation {
            assessment_id: "id".to_string(),
            actor: "human".to_string(),
            action: "approve".to_string(),
            comment: Some("lgtm".to_string()),
            timestamp: chrono::Utc::now(),
        };
        let json = serde_json::to_string(&validation).unwrap();
        let deserialized: HumanValidation = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized, validation);
    }
}
