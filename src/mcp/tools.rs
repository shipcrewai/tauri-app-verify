use schemars::JsonSchema;
use serde::Deserialize;

pub const VERIFY_AUTONOMOUS: &str = "verify_autonomous";
pub const VERIFY_LIVE: &str = "verify_live";
pub const SELF_VERIFY: &str = "self_verify";
pub const CAPTURE_BASELINE: &str = "capture_baseline";
pub const APPROVE_ASSESSMENT: &str = "approve_assessment";
pub const APPLY_ASSESSMENT_FIX: &str = "apply_assessment_fix";
pub const REJECT_ASSESSMENT: &str = "reject_assessment";
pub const ADD_ASSESSMENT_COMMENT: &str = "add_assessment_comment";
pub const HEALTH_PING: &str = "health/ping";

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VerifyAutonomousParams {
    pub repo_key: String,
    pub task: String,
    #[serde(default)]
    pub checkpoint: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct VerifyLiveParams {
    pub repo_key: String,
    pub task: String,
    #[serde(default)]
    pub checkpoint: Option<String>,
    #[serde(default)]
    pub watch_changes: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SelfVerifyParams {
    pub repo_key: String,
    pub task: String,
    #[serde(default)]
    pub checkpoint: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CaptureBaselineParams {
    pub repo_key: String,
    pub checkpoint: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApproveAssessmentParams {
    pub assessment_id: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplyAssessmentFixParams {
    pub assessment_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RejectAssessmentParams {
    pub assessment_id: String,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddAssessmentCommentParams {
    pub assessment_id: String,
    pub comment: String,
}
