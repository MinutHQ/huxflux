//! What a merge needs, what stands in its way, and whether it may go past that. Pure.

use std::collections::BTreeSet;

use huxflux_kernel::{Error, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::pulls_host::{HostCapability, PullState, Reason, Summary};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeMethod {
    /// Every commit, and one that joins them.
    Merge,
    /// One commit with all of the work.
    Squash,
    /// Every commit again, on top of the line that it is merged into.
    Rebase,
}

/// Something that stands in the way, as the host says it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Blocker {
    pub reason: Reason,
    /// Tells it apart from others with the same reason, such as the name of a check.
    pub name: Option<String>,
    /// More about it, as a whole sentence.
    pub note: Option<String>,
    /// Whether someone with the right to do so can merge without it. Conflicts never are.
    #[serde(default)]
    pub can_skip: bool,
}

/// Everything about a merge, read just before it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MergeState {
    pub summary: Summary,
    /// The ways that the repository allows.
    pub methods: Vec<MergeMethod>,
    pub usual: Option<MergeMethod>,
    /// All of them, also those that wouldn't stop this user. One that isn't listed would be skipped without a word.
    pub blockers: Vec<Blocker>,
    /// The host says that this user may merge without what is required.
    #[serde(default)]
    pub may_skip: bool,
    #[serde(default)]
    pub is_queued: bool,
    /// The host deletes the line by itself after a merge.
    #[serde(default)]
    pub deletes_line: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MergeOrder {
    /// The host may only merge this commit.
    pub commit: String,
    pub method: MergeMethod,
    pub title: Option<String>,
    pub text: Option<String>,
    /// It goes into the host's merge queue. False if there is none, or to go past it.
    pub joins_queue: bool,
    /// False for every ordinary merge. Then nothing may be skipped, even if the user has the right to.
    pub skip_requirements: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Merging {
    Merged,
    /// The host merges it once it is its turn.
    Queued,
    /// The host is still at it. It is asked again with this.
    Pending(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = PullRequirement)]
pub struct Requirement {
    /// To name it in the request that skips it.
    pub id: String,
    pub reason: Reason,
    /// Such as the name of a check.
    pub name: Option<String>,
    /// For the user, in plain words.
    pub text: String,
    /// Whether this user can merge without it.
    pub can_be_skipped: bool,
}

/// What an app needs to offer a merge, as it is now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = PullMergeOptions)]
#[expect(clippy::struct_excessive_bools, reason = "apps read each of them by its name")]
pub struct MergeOptions {
    /// Name it in the request, so that nothing else is merged.
    pub commit: String,
    pub state: PullState,
    pub methods: Vec<MergeMethod>,
    /// The one to offer first.
    pub usual: Option<MergeMethod>,
    /// Nothing stands in the way of an ordinary merge.
    pub can_merge: bool,
    /// An ordinary merge puts it into the host's queue instead of merging it at once.
    pub joins_queue: bool,
    pub is_queued: bool,
    /// What stands in the way. Exactly these are skipped by a merge past the requirements.
    pub blockers: Vec<Requirement>,
    /// The host lets this user merge past everything in `blockers`.
    pub can_skip: bool,
    /// The host deletes the line by itself after a merge.
    pub deletes_line: bool,
}

impl MergeState {
    pub(crate) fn options(&self, capabilities: &[HostCapability]) -> MergeOptions {
        let may_skip = self.may_skip && capabilities.contains(&HostCapability::MergePastRequirements);
        let base = &self.summary.base;
        let blockers: Vec<_> = self.blockers.iter().map(|one| one.describe(base, may_skip)).collect();
        let is_open = self.summary.state.is_open();
        MergeOptions {
            commit: self.summary.commit.clone(),
            state: self.summary.state,
            methods: self.methods.clone(),
            usual: self.usual.filter(|usual| self.methods.contains(usual)).or(self.methods.first().copied()),
            can_merge: is_open && !self.methods.is_empty() && blockers.iter().all(Requirement::is_queue),
            joins_queue: blockers.iter().any(Requirement::is_queue),
            is_queued: self.is_queued,
            can_skip: is_open && !blockers.is_empty() && blockers.iter().all(|one| one.can_be_skipped),
            blockers,
            deletes_line: self.deletes_line,
        }
    }
}

impl Blocker {
    fn describe(&self, base: &str, may_skip: bool) -> Requirement {
        let Self { reason, name, note, can_skip } = self;
        let word = reason.as_str();
        let check =
            name.as_ref().map_or_else(|| "A required check".into(), |name| format!("The check {name}"));
        let text = match reason {
            Reason::Conflicts => format!("It conflicts with {base}."),
            Reason::ChecksFailing => format!("{check} failed."),
            Reason::ChecksPending => format!("{check} hasn't passed yet."),
            Reason::ReviewNeeded => "An approval is missing.".into(),
            Reason::ChangesRequested => "A reviewer wants changes.".into(),
            Reason::ThreadsOpen => "There are open threads.".into(),
            Reason::Behind => format!("It needs the newest commits of {base} first."),
            Reason::Draft => "It is a draft.".into(),
            Reason::MergeQueue => "It has to go through the merge queue.".into(),
            Reason::NotAllowed => "Your account may not merge here.".into(),
            Reason::Other if note.is_some() => String::new(),
            Reason::Other => "The code host doesn't allow it, and doesn't say why.".into(),
        };
        let note = note.iter().map(String::as_str);
        let text = std::iter::once(text.as_str()).chain(note).filter(|part| !part.is_empty());
        Requirement {
            id: name.as_ref().map_or_else(|| word.into(), |name| format!("{word}:{name}")),
            reason: *reason,
            name: name.clone(),
            text: text.collect::<Vec<_>>().join(" "),
            // Whatever a host says, nobody can decide how two versions of a file fit together.
            can_be_skipped: may_skip && *can_skip && *reason != Reason::Conflicts,
        }
    }
}

impl Requirement {
    /// It only makes an ordinary merge slower.
    fn is_queue(&self) -> bool {
        self.reason == Reason::MergeQueue
    }
}

fn listed<'a>(all: impl Iterator<Item = &'a Requirement>) -> String {
    all.map(|one| one.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// What is skipped, which is nothing for an ordinary merge. `skip` holds what the user agreed to.
pub(crate) fn allowed(
    options: &MergeOptions,
    commit: &str,
    skip: Option<&BTreeSet<String>>,
) -> Result<Vec<Requirement>> {
    if options.commit != commit {
        let text = "There is a newer commit than the one you saw. Look at it before you merge.";
        return Err(Error::conflict("newer_commit", text));
    }
    if !options.state.is_open() {
        return Err(Error::conflict("pull_closed", "It is closed."));
    }
    let blockers = &options.blockers;
    let Some(agreed) = skip else {
        if options.can_merge {
            return Ok(Vec::new());
        }
        let why = listed(blockers.iter().filter(|one| !one.is_queue()));
        let why = if why.is_empty() { "The repository allows no way to merge.".into() } else { why };
        return Err(Error::conflict("cannot_merge", why));
    };
    if let Some(new) = blockers.iter().find(|one| !agreed.contains(&one.id)) {
        let text = format!("Something else stands in the way now: {}", new.text);
        return Err(Error::conflict("requirements_changed", text));
    }
    if blockers.is_empty() || options.can_skip {
        return Ok(blockers.clone());
    }
    let fixed = listed(blockers.iter().filter(|one| !one.can_be_skipped));
    Err(Error::conflict("cannot_skip", format!("You can't merge past this: {fixed}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [HostCapability; 2] = [HostCapability::Merge, HostCapability::MergePastRequirements];

    fn blocker(reason: Reason, name: Option<&str>, can_skip: bool) -> Blocker {
        Blocker { reason, name: name.map(Into::into), note: None, can_skip }
    }

    fn state(may_skip: bool, blockers: Vec<Blocker>) -> MergeState {
        let summary = Summary {
            number: 1,
            url: String::new(),
            title: String::new(),
            state: PullState::Open,
            author: String::new(),
            from: None,
            line: "a".into(),
            commit: "c1".into(),
            base: "main".into(),
            created_at_ms: 0,
            updated_at_ms: 0,
            closed_at_ms: None,
            lines: None,
        };
        MergeState {
            summary,
            methods: vec![MergeMethod::Squash, MergeMethod::Merge],
            usual: Some(MergeMethod::Merge),
            blockers,
            may_skip,
            is_queued: false,
            deletes_line: false,
        }
    }

    fn decide(state: &MergeState, skip: Option<&[&str]>) -> std::result::Result<Vec<String>, String> {
        let agreed = skip.map(|skip| skip.iter().map(|id| (*id).to_owned()).collect());
        let skipped = allowed(&state.options(&ALL), "c1", agreed.as_ref());
        skipped.map(|all| all.into_iter().map(|one| one.id).collect()).map_err(|error| error.code().into())
    }

    #[test]
    fn an_ordinary_merge_skips_nothing_even_for_an_administrator() {
        let state = state(true, vec![blocker(Reason::ChecksFailing, Some("test"), true)]);
        assert!(state.options(&ALL).can_skip);
        assert_eq!(decide(&state, None), Err("cannot_merge".into()));
    }

    #[test]
    fn only_what_the_user_agreed_to_is_skipped() {
        let two = vec![
            blocker(Reason::ChecksFailing, Some("test"), true),
            blocker(Reason::ReviewNeeded, None, true),
        ];
        let mut state = state(true, two);
        let both = ["checks_failing:test", "review_needed"];
        assert_eq!(decide(&state, Some(&both)), Ok(both.map(Into::into).into()));
        assert_eq!(decide(&state, Some(&both[..1])), Err("requirements_changed".into()));
        assert_eq!(decide(&state, Some(&[])), Err("requirements_changed".into()));
        assert_eq!(
            decide(&state, Some(&["checks_failing", "review_needed"])),
            Err("requirements_changed".into())
        );
        state.blockers.pop();
        assert_eq!(decide(&state, Some(&both)), Ok(vec![both[0].into()]), "less than agreed is fine");
        state.blockers.pop();
        assert_eq!(decide(&state, Some(&both)), Ok(Vec::new()));
    }

    #[test]
    fn some_things_and_some_users_can_never_skip() {
        let failing = || blocker(Reason::ChecksFailing, None, true);
        let conflicts = blocker(Reason::Conflicts, None, true);
        let cases = [
            state(false, vec![failing()]),
            state(true, vec![failing(), blocker(Reason::Draft, None, false)]),
            state(true, vec![failing(), conflicts]),
        ];
        for state in cases {
            let all: Vec<_> = state.options(&ALL).blockers.into_iter().map(|one| one.id).collect();
            let all: Vec<_> = all.iter().map(String::as_str).collect();
            assert_eq!(decide(&state, Some(&all)), Err("cannot_skip".into()));
        }
        let state = state(true, vec![failing()]);
        assert!(!state.options(&[HostCapability::Merge]).can_skip, "the host has no such thing");
    }

    #[test]
    fn a_queue_slows_an_ordinary_merge_and_has_to_be_named_to_go_past_it() {
        let state = state(true, vec![blocker(Reason::MergeQueue, None, true)]);
        let options = state.options(&ALL);
        assert!(options.can_merge && options.joins_queue);
        assert_eq!(decide(&state, None), Ok(Vec::new()));
        assert_eq!(decide(&state, Some(&[])), Err("requirements_changed".into()));
        assert_eq!(decide(&state, Some(&["merge_queue"])), Ok(vec!["merge_queue".into()]));
    }

    #[test]
    fn another_commit_or_a_closed_one_is_refused_first() {
        let mut state = state(true, Vec::new());
        let options = state.options(&ALL);
        assert_eq!(allowed(&options, "c0", None).unwrap_err().code(), "newer_commit");
        state.summary.state = PullState::Closed;
        assert_eq!(decide(&state, None), Err("pull_closed".into()));
        state.summary.state = PullState::Open;
        state.methods.clear();
        assert_eq!(decide(&state, None), Err("cannot_merge".into()));
    }

    #[test]
    fn the_text_says_what_is_wrong() {
        let mut other = blocker(Reason::Other, Some("signatures"), false);
        other.note = Some("Commits must be signed.".into());
        let all = [
            (blocker(Reason::ChecksPending, Some("test"), true), "The check test hasn't passed yet."),
            (blocker(Reason::Conflicts, None, false), "It conflicts with main."),
            (other, "Commits must be signed."),
        ];
        for (blocker, text) in all {
            assert_eq!(blocker.describe("main", false).text, text);
        }
        let usual = state(false, Vec::new()).options(&ALL).usual;
        assert_eq!(usual, Some(MergeMethod::Merge));
    }
}
