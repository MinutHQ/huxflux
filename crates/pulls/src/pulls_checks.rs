use serde::Serialize;
use utoipa::ToSchema;

use crate::pulls_host::{CheckState, Details, Summary};

/// All checks of the newest commit in one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PullChecks)]
pub enum ChecksState {
    None,
    /// At least one runs, or can't be read yet.
    Running,
    Passed,
    /// At least one failed or was cancelled.
    Failed,
}

pub(crate) fn checks_state(summary: Option<&Summary>, details: Option<&Details>) -> ChecksState {
    let Some(details) = details else { return ChecksState::None };
    if details.checks.is_empty() {
        return ChecksState::None;
    }
    if summary.is_some_and(|summary| summary.commit != details.summary.commit) {
        return ChecksState::Running;
    }
    let has = |states: &[CheckState]| details.checks.iter().any(|check| states.contains(&check.state));
    if has(&[CheckState::Failed, CheckState::Cancelled]) {
        ChecksState::Failed
    } else if has(&[CheckState::Pending, CheckState::Unknown]) {
        ChecksState::Running
    } else {
        ChecksState::Passed
    }
}
