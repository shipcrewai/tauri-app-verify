//! `verify_autonomous` MCP tool implementation.
//!
//! The tool takes a target repository (by URL or local path) and a verification task,
//! performs an isolated deterministic build, launches the resulting binary, and runs
//! the vision-model self-verify flow. The temporary workspace is always cleaned up.

use crate::build::orchestrate::{AutonomousConfig, ModeAResult, OrchestrateError, Orchestrator};
use crate::llm::client::LlmConfig;
use crate::mcp::tools::VerifyAutonomousParams;
use crate::report::structured::VerifyReport;
use crate::BaselineConfig;
use thiserror::Error;

/// Errors that can occur while running `verify_autonomous`.
#[derive(Debug, Error)]
pub enum VerifyAutonomousError {
    #[error("orchestration failed: {0}")]
    Orchestrate(#[from] OrchestrateError),
    #[error("missing source: provide `source_url` or set `repo_key` to a local path")]
    MissingSource,
}

/// Run a full autonomous verification from an isolated, deterministic build.
///
/// If `params.source_url` is provided it is used as the source to clone or copy.
/// Otherwise `params.repo_key` is treated as a local path.
pub async fn verify_autonomous(
    params: VerifyAutonomousParams,
) -> Result<VerifyReport, VerifyAutonomousError> {
    let source = autonomous_source(&params)?;
    let config = autonomous_config(params, source);
    let llm_config = LlmConfig::from_env().unwrap_or_default();
    let orchestrator = Orchestrator::default_for_config(llm_config)?;
    let result: ModeAResult = orchestrator.run(config).await?;
    Ok(result.report)
}

/// Test-friendly entry point that runs `verify_autonomous` with an injected orchestrator.
pub async fn verify_autonomous_with_orchestrator(
    params: VerifyAutonomousParams,
    orchestrator: &Orchestrator,
) -> Result<VerifyReport, VerifyAutonomousError> {
    let source = autonomous_source(&params)?;
    let config = autonomous_config(params, source);
    let result: ModeAResult = orchestrator.run(config).await?;
    Ok(result.report)
}

fn autonomous_source(params: &VerifyAutonomousParams) -> Result<String, VerifyAutonomousError> {
    let source = params
        .source_url
        .clone()
        .unwrap_or_else(|| params.repo_key.clone());
    if source.is_empty() {
        Err(VerifyAutonomousError::MissingSource)
    } else {
        Ok(source)
    }
}

fn autonomous_config(params: VerifyAutonomousParams, source: String) -> AutonomousConfig {
    AutonomousConfig {
        repo_key: params.repo_key,
        task: params.task,
        checkpoint: params.checkpoint,
        source,
        baseline_config: BaselineConfig::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tools::VerifyAutonomousParams;

    #[test]
    fn missing_source_returns_error() {
        let params = VerifyAutonomousParams {
            repo_key: "".to_string(),
            task: "Check UI".to_string(),
            checkpoint: None,
            source_url: None,
        };
        let err = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(verify_autonomous(params))
            .unwrap_err();
        assert!(err.to_string().contains("missing source"));
    }
}
