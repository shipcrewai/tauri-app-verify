use crate::report::structured::{AiAssessment, AssessmentStatus, Finding, ProposedFix};
use base64::Engine as _;

/// Render an AI assessment as human-readable Markdown with an embedded
/// base64 screenshot, a checklist of findings, and proposed fixes.
pub fn assessment_to_markdown(assessment: &AiAssessment, screenshot_png: &[u8]) -> String {
    let mut md = String::new();

    md.push_str("# AI Assessment Report\n\n");
    md.push_str(&format!(
        "**Overall status:** `{}`\n\n",
        format_status(&assessment.status)
    ));
    md.push_str(&format!("**Confidence:** {:.2}\n\n", assessment.confidence));

    let data_uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(screenshot_png)
    );
    md.push_str(&format!("![Captured screenshot]({})\n\n", data_uri));

    if assessment.findings.is_empty() {
        md.push_str("_No specific checks were reported._\n\n");
    } else {
        md.push_str("## Findings\n\n");
        for finding in &assessment.findings {
            render_finding(&mut md, finding);
        }
    }

    if !assessment.proposed_fixes.is_empty() {
        md.push_str("\n## Proposed fixes\n\n");
        for fix in &assessment.proposed_fixes {
            render_proposed_fix(&mut md, fix);
        }
    }

    md
}

fn format_status(status: &AssessmentStatus) -> &'static str {
    match status {
        AssessmentStatus::Pass => "pass",
        AssessmentStatus::NeedsReview => "needs_review",
        AssessmentStatus::Fail => "fail",
    }
}

fn render_finding(md: &mut String, finding: &Finding) {
    md.push_str(&format!(
        "- [ ] **{}** — {}\n",
        finding.check.name, finding.detail
    ));
    md.push_str(&format!(
        "  - Status: `{}`\n",
        format_status(&finding.check.status)
    ));
    if !finding.check.description.is_empty() {
        md.push_str(&format!("  - Description: {}\n", finding.check.description));
    }
    if !finding.check.details.is_empty() {
        md.push_str(&format!("  - Details: {}\n", finding.check.details));
    }
}

fn render_proposed_fix(md: &mut String, fix: &ProposedFix) {
    md.push_str(&format!("- {}\n", fix.description));
    if let Some(path) = &fix.file_path {
        md.push_str(&format!("  - File: `{}`\n", path));
    }
    if let Some(code) = &fix.code_snippet {
        md.push_str("  - Suggestion:\n");
        md.push_str("    ```\n");
        for line in code.lines() {
            md.push_str(&format!("    {}\n", line));
        }
        md.push_str("    ```\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::structured::Check;

    fn sample_assessment() -> AiAssessment {
        AiAssessment {
            status: AssessmentStatus::NeedsReview,
            confidence: 0.82,
            findings: vec![
                Finding {
                    check: Check {
                        name: "login_button_visible".to_string(),
                        description: "The primary login button should be visible.".to_string(),
                        status: AssessmentStatus::Pass,
                        details: "Button is present and centered.".to_string(),
                    },
                    detail: "Login button is visible and centered in the viewport.".to_string(),
                },
                Finding {
                    check: Check {
                        name: "heading_alignment".to_string(),
                        description: "The page heading should be left-aligned.".to_string(),
                        status: AssessmentStatus::Fail,
                        details: "Heading appears centered instead of left-aligned.".to_string(),
                    },
                    detail: "Heading alignment does not match the specification.".to_string(),
                },
            ],
            proposed_fixes: vec![ProposedFix {
                description: "Set text-align: left on the heading selector.".to_string(),
                file_path: Some("src/styles.css".to_string()),
                code_snippet: Some("h1 { text-align: left; }".to_string()),
            }],
            raw_evidence: serde_json::Value::Null,
        }
    }

    #[test]
    fn markdown_contains_screenshot_data_uri() {
        let assessment = sample_assessment();
        let png = vec![0x89, 0x50, 0x4e, 0x47];
        let md = assessment_to_markdown(&assessment, &png);
        assert!(md.contains("# AI Assessment Report"));
        assert!(md.contains("data:image/png;base64,"));
        assert!(md.contains("Captured screenshot"));
    }

    #[test]
    fn markdown_lists_findings_as_checklist() {
        let assessment = sample_assessment();
        let md = assessment_to_markdown(&assessment, &[]);
        assert!(md.contains("## Findings"));
        assert!(md.contains("- [ ] **login_button_visible**"));
        assert!(md.contains("- [ ] **heading_alignment**"));
        assert!(md.contains("Status: `pass`"));
        assert!(md.contains("Status: `fail`"));
        assert!(md.contains("Login button is visible and centered"));
        assert!(md.contains("Heading alignment does not match"));
    }

    #[test]
    fn markdown_renders_proposed_fixes() {
        let assessment = sample_assessment();
        let md = assessment_to_markdown(&assessment, &[]);
        assert!(md.contains("## Proposed fixes"));
        assert!(md.contains("Set text-align: left on the heading selector."));
        assert!(md.contains("src/styles.css"));
        assert!(md.contains("h1 { text-align: left; }"));
    }

    #[test]
    fn markdown_shows_overall_status_and_confidence() {
        let assessment = sample_assessment();
        let md = assessment_to_markdown(&assessment, &[]);
        assert!(md.contains("**Overall status:** `needs_review`"));
        assert!(md.contains("**Confidence:** 0.82"));
    }

    #[test]
    fn markdown_handles_empty_findings() {
        let assessment = AiAssessment {
            status: AssessmentStatus::Pass,
            confidence: 0.95,
            findings: vec![],
            proposed_fixes: vec![],
            raw_evidence: serde_json::Value::Null,
        };
        let md = assessment_to_markdown(&assessment, &[]);
        assert!(md.contains("_No specific checks were reported._"));
    }
}
