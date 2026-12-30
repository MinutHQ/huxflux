//! How a task gets its repository, and when a worker may start there. Pure.

use huxflux_kernel::{Error, ProjectId, RepositoryId, Result, TaskId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RepositoryChoice {
    /// The hub is still looking for the right one.
    Waiting,
    /// Follows from something that is known, so a worker can start there.
    Known { because: String },
    /// Only a guess. A worker starts there once someone has seen it, and names it when assigning the task.
    Likely { because: String, options: Vec<RepositoryOption> },
    /// Someone has to choose. The most likely come first.
    Ask { options: Vec<RepositoryOption> },
    /// The user chose it.
    ByUser,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RepositoryOption {
    pub repository: RepositoryId,
    /// How likely it is. Missing if nobody could tell.
    pub percent: Option<u8>,
}

/// What a repository has to be chosen for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undecided {
    pub task: TaskId,
    pub project: Option<ProjectId>,
    pub title: String,
    pub text: String,
    /// The key of its issue, such as `WEB-12`.
    pub issue: Option<String>,
    /// People wrote it in an issue tracker, so what it says is no more than a hint.
    pub is_from_outside: bool,
}

/// What the user chose for an earlier task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub title: String,
    pub text: String,
    pub issue: Option<String>,
    pub repository: RepositoryId,
}

impl RepositoryChoice {
    /// The hub made it, so it is out of date once the text is another.
    pub(crate) const fn is_from_text(&self) -> bool {
        !matches!(self, Self::ByUser)
    }
}

/// Fails unless a new worker can start without anyone naming the repository.
pub(crate) fn check_settled(choice: Option<&RepositoryChoice>) -> Result<()> {
    let (code, text) = match choice {
        None | Some(RepositoryChoice::Known { .. } | RepositoryChoice::ByUser) => return Ok(()),
        Some(RepositoryChoice::Waiting) => (
            "choosing_repository",
            "The hub is still choosing a repository. Name one, or try again in a moment.",
        ),
        Some(RepositoryChoice::Likely { .. }) => (
            "repository_not_confirmed",
            "The repository is only a guess. Name it to confirm it, or name another.",
        ),
        Some(RepositoryChoice::Ask { .. }) => {
            ("repository_needed", "It isn't clear in which repository this belongs. Name one.")
        }
    };
    Err(Error::conflict(code, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_starts_in_a_guess() {
        let repository = RepositoryId::generate();
        let options = vec![RepositoryOption { repository, percent: Some(95) }];
        let because = String::new;
        let code = |choice| check_settled(Some(&choice)).map_err(|error| error.code()).err();
        assert!(check_settled(None).is_ok());
        assert_eq!(code(RepositoryChoice::ByUser), None);
        assert_eq!(code(RepositoryChoice::Known { because: because() }), None);
        assert_eq!(code(RepositoryChoice::Waiting), Some("choosing_repository"));
        let likely = RepositoryChoice::Likely { because: because(), options: options.clone() };
        assert_eq!(code(likely), Some("repository_not_confirmed"));
        assert_eq!(code(RepositoryChoice::Ask { options }), Some("repository_needed"));
    }
}
