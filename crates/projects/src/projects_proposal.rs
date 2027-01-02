//! What a leader asks the user for, before a project starts or gets more.

use huxflux_agents::{Choice, check_reason};
use huxflux_kernel::{Error, Result, check_name};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::projects_model::{ProjectChange, check_goal, check_limits};

const MAX_USES: usize = 20;

/// What the leader wants. The user approves it, changes it or says no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Proposal {
    pub name: String,
    pub goal: String,
    /// How many can work at once, besides the leader.
    pub workers: u32,
    /// How many the whole project may use, without those read from a prompt cache. Missing means no limit.
    pub tokens: Option<u64>,
    /// What its workers are meant to run on. The leader can still choose otherwise, within what you allow.
    #[serde(default)]
    pub uses: Vec<PlannedUse>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PlannedUse {
    #[serde(flatten)]
    pub choice: Choice,
    /// What it is for, and why.
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum ProposalAnswer {
    /// As proposed, except for what is given here.
    Approve(Box<ProjectChange>),
    /// Everything stays as it is. The leader gets the comment.
    Decline { comment: Option<String> },
}

pub(crate) fn check_proposal(proposal: &Proposal) -> Result<Proposal> {
    check_limits(Some(proposal.workers), proposal.tokens)?;
    if proposal.uses.len() > MAX_USES {
        return Err(Error::invalid(
            "too_many_uses",
            format!("Name at most {MAX_USES} harnesses and models."),
        ));
    }
    let checked =
        |one: &PlannedUse| Ok(PlannedUse { choice: one.choice.clone(), reason: check_reason(&one.reason)? });
    Ok(Proposal {
        name: check_name(&proposal.name)?.to_owned(),
        goal: check_goal(&proposal.goal)?,
        uses: proposal.uses.iter().map(checked).collect::<Result<_>>()?,
        ..*proposal
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposal_says_why_it_needs_something() {
        let choice = Choice { harness: "a".into(), account: None, model: None, effort: None };
        let one = |reason: &str| PlannedUse { choice: choice.clone(), reason: reason.into() };
        let proposal =
            |uses| Proposal { name: " a ".into(), goal: " b ".into(), workers: 1, tokens: None, uses };
        let checked = check_proposal(&proposal(vec![one(" tests ")])).unwrap();
        assert_eq!((checked.name.as_str(), checked.goal.as_str()), ("a", "b"));
        assert_eq!(checked.uses, [one("tests")]);
        let code = |uses| check_proposal(&proposal(uses)).unwrap_err().code();
        assert_eq!(code(vec![one(" ")]), "reason_missing");
        assert_eq!(code(vec![one("x"); MAX_USES + 1]), "too_many_uses");
    }
}
