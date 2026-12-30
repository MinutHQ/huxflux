use std::collections::BTreeMap;

use huxflux_decisions::{Choice, Deciders, Question, Verdict, ask};
use huxflux_kernel::{ProjectId, RepositoryId, Result};
use huxflux_store::Store;
use huxflux_tasks::{Confirmed, RepositoryChoice, RepositoryOption, confirmed_repositories};
use huxflux_workspaces::{Repository, project_lines, repositories};
use rusqlite::Connection;
use serde::Serialize;
use utoipa::ToSchema;

use crate::placement_facts::{Fact, fact, path_of};

/// A choice between more is for the user's own search.
const MOST_OPTIONS: usize = 8;
/// More make a decider slow, and its answer worse.
const MOST_ASKED: usize = 40;

/// What needs a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub text: String,
    pub project: Option<ProjectId>,
    /// Anyone could have written it, so an address in it is only a hint.
    pub is_from_outside: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Placed {
    pub repository: Option<RepositoryId>,
    /// Missing if there are no repositories.
    pub choice: Option<RepositoryChoice>,
}

struct Known {
    candidates: Vec<Repository>,
    only_one_in_project: bool,
    confirmed: Vec<Confirmed>,
}

fn known(connection: &Connection, project: Option<ProjectId>) -> Result<Known> {
    let mut candidates = repositories(connection)?;
    let lines = project.map(|project| project_lines(connection, project)).transpose()?.unwrap_or_default();
    if !lines.is_empty() {
        candidates.retain(|known| lines.iter().any(|line| line.repository == known.id));
    }
    let only_one_in_project = lines.len() == 1 && candidates.len() == 1;
    Ok(Known { candidates, only_one_in_project, confirmed: confirmed_repositories(connection)? })
}

/// Starts nothing and saves nothing. `ask_decider` is false if it was just found not to answer.
pub async fn place(store: &Store, deciders: &Deciders, asked: Asked, ask_decider: bool) -> Result<Placed> {
    let Asked { text, project, is_from_outside } = asked;
    let Known { candidates, only_one_in_project, confirmed } =
        store.read(move |connection| known(connection, project)).await?;
    let settled = |repository, choice| Placed { repository: Some(repository), choice: Some(choice) };
    let likely = |repository, because, mut options: Vec<RepositoryOption>| {
        options.sort_by_key(|option| option.repository != repository);
        settled(repository, RepositoryChoice::Likely { because, options })
    };
    if let [only] = candidates.as_slice() {
        let options = options(&candidates, &[], &confirmed);
        return Ok(if only_one_in_project {
            settled(only.id, RepositoryChoice::Known { because: "The project works only here.".into() })
        } else {
            likely(only.id, "It is the only one.".into(), options)
        });
    }
    if candidates.is_empty() {
        return Ok(Placed { repository: None, choice: None });
    }
    let mentioned = match fact(&text, &candidates, &confirmed) {
        Fact::Certain(id, because) if !is_from_outside => {
            return Ok(settled(id, RepositoryChoice::Known { because }));
        }
        Fact::Certain(id, because) | Fact::Probable(id, because) => {
            return Ok(likely(id, because, options(&candidates, &[id], &confirmed)));
        }
        Fact::Unknown(mentioned) => mentioned,
    };
    let mut options = options(&candidates, &mentioned, &confirmed);
    if ask_decider && candidates.len() <= MOST_ASKED {
        let labels = labels(&candidates);
        if let Some(verdict) = ask(store, deciders, question(text, &candidates, &labels)).await? {
            let chosen = add_percentages(&mut options, &verdict, &candidates, &labels);
            if let Some(id) = chosen {
                return Ok(likely(id, "It fits the task best.".into(), options));
            }
        }
    }
    options.truncate(MOST_OPTIONS);
    Ok(Placed { repository: None, choice: Some(RepositoryChoice::Ask { options }) })
}

/// Those that were mentioned, then those that the user chooses most.
fn options(
    candidates: &[Repository],
    mentioned: &[RepositoryId],
    confirmed: &[Confirmed],
) -> Vec<RepositoryOption> {
    let mut uses = BTreeMap::<RepositoryId, usize>::new();
    for earlier in confirmed {
        *uses.entry(earlier.repository).or_default() += 1;
    }
    let mut all: Vec<_> = candidates.iter().map(|known| known.id).collect();
    all.sort_by_key(|id| {
        let count = uses.get(id).copied().unwrap_or_default();
        (!mentioned.contains(id), std::cmp::Reverse(count))
    });
    all.into_iter().map(|repository| RepositoryOption { repository, percent: None }).collect()
}

/// Names, or addresses if two have the same name.
fn labels(candidates: &[Repository]) -> Vec<String> {
    let is_taken = |name: &str| candidates.iter().filter(|other| other.name == name).count() > 1;
    let label = |known: &Repository| match &known.url {
        Some(url) if is_taken(&known.name) => path_of(url),
        None if is_taken(&known.name) => format!("{} {}", known.name, known.id),
        _ => known.name.clone(),
    };
    candidates.iter().map(label).collect()
}

fn question(text: String, candidates: &[Repository], labels: &[String]) -> Question {
    let option = |(known, name): (&Repository, &String)| Choice {
        name: name.clone(),
        description: known.url.as_deref().map(path_of),
    };
    Question {
        text,
        question: "In which code repository does the work in this text belong?".into(),
        options: candidates.iter().zip(labels).map(option).collect(),
    }
}

/// Puts the likeliest first, and returns the chosen one.
fn add_percentages(
    options: &mut [RepositoryOption],
    verdict: &Verdict,
    candidates: &[Repository],
    labels: &[String],
) -> Option<RepositoryId> {
    let id = |name: &str| {
        let found = candidates.iter().zip(labels).find(|(_, label)| *label == name);
        found.map(|(known, _)| known.id)
    };
    for (name, probability) in &verdict.ranked {
        let found = options.iter_mut().find(|option| Some(option.repository) == id(name));
        if let Some(option) = found {
            option.percent = Some(percent(*probability));
        }
    }
    options.sort_by_key(|option| std::cmp::Reverse(option.percent));
    verdict.chosen.as_deref().and_then(id)
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "always from 0 to 100")]
fn percent(probability: f64) -> u8 {
    (probability.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_with_the_same_name_can_be_told_apart() {
        let repository = |name: &str, url: Option<&str>| Repository {
            id: RepositoryId::generate(),
            name: name.into(),
            url: url.map(Into::into),
        };
        let all = [
            repository("web", Some("https://github.com/acme/web")),
            repository("web", Some("git@github.com:other/web.git")),
            repository("api", None),
        ];
        assert_eq!(labels(&all), ["github.com/acme/web", "github.com/other/web", "api"]);
    }
}
