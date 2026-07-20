use crate::report::structured::{AiAssessment, VerifyReport};
use crate::verify::human_format::assessment_to_markdown;

/// Render a complete [`VerifyReport`] as Markdown suitable for human review.
///
/// The embedded screenshot and per-check findings are preserved from the
/// underlying AI assessment.
pub fn report_to_markdown(report: &VerifyReport) -> String {
    let assessment = AiAssessment {
        status: report.status,
        confidence: report.confidence,
        findings: report.findings.clone(),
        proposed_fixes: report.proposed_fixes.clone(),
        raw_evidence: report.raw_evidence.clone(),
    };
    assessment_to_markdown(&assessment, &report.screenshot_png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::structured::{
        AssessmentStatus, Check, Finding, HumanValidation, VerifyReport,
    };
    use crate::verify::diff::DiffResult;

    #[test]
    fn report_to_markdown_uses_confidence_tier_status() {
        let report = VerifyReport {
            assessment_id: "id".to_string(),
            repo_key: "repo".to_string(),
            task: "task".to_string(),
            status: AssessmentStatus::NeedsReview,
            confidence: 0.82,
            findings: vec![Finding {
                check: Check {
                    name: "alignment".to_string(),
                    description: "".to_string(),
                    status: AssessmentStatus::Fail,
                    details: "".to_string(),
                },
                detail: "Alignment is off.".to_string(),
            }],
            proposed_fixes: vec![],
            raw_evidence: serde_json::Value::Null,
            screenshot_png: vec![0x89, 0x50, 0x4e, 0x47],
            baseline_diff: Some(DiffResult {
                image_diff_ratio: 0.1,
                dom_drift_summary: "drift".to_string(),
                changed_selectors: vec!["body".to_string()],
            }),
        };

        let md = report_to_markdown(&report);
        assert!(md.contains("needs_review"));
        assert!(md.contains("0.82"));
        assert!(md.contains("data:image/png;base64,"));
        assert!(md.contains("Alignment is off."));
    }

    #[test]
    fn human_validation_round_trips() {
        let validation = HumanValidation {
            assessment_id: "id".to_string(),
            actor: "tester".to_string(),
            action: "approve".to_string(),
            comment: None,
            timestamp: chrono::Utc::now(),
        };
        let json = serde_json::to_string(&validation).unwrap();
        let parsed: HumanValidation = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, validation);
    }
}
