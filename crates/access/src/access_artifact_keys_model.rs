//! What another system may do with artifacts of this hub. Pure.

use std::collections::BTreeSet;

use huxflux_commonartifacts::{Right, Rights};
use huxflux_kernel::{ArtifactId, ArtifactKeyId, Error, ProjectId, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Being used is saved this often at most.
const USED_EVERY_MS: i64 = 60 * 1000;
const MOST_ARTIFACTS: usize = 1000;

/// Which artifacts a key is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeyReach {
    /// All, also those that are made later.
    Everything,
    /// Those that are in this project at the time. New ones can only be made there.
    Project { project: ProjectId },
    /// Only these. It can't make new ones.
    Artifacts { artifacts: BTreeSet<ArtifactId> },
}

impl Default for KeyReach {
    fn default() -> Self {
        Self::Artifacts { artifacts: BTreeSet::new() }
    }
}

/// The key of another system that artifacts are exchanged with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArtifactKey {
    pub id: ArtifactKeyId,
    /// The system that has it.
    pub name: String,
    pub reach: KeyReach,
    /// The most that it may do, for the user and their agents there. Each artifact can allow less.
    pub can: Rights,
    pub created_at_ms: i64,
    /// To the minute.
    pub last_used_at_ms: Option<i64>,
}

/// What the user chooses. Without a choice, it reads nothing but what they pick.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyContent {
    pub name: String,
    #[serde(default)]
    pub reach: KeyReach,
    #[serde(default = "only_read")]
    pub can: Rights,
}

fn only_read() -> Rights {
    [Right::Read].into_iter().collect()
}

impl KeyContent {
    pub(crate) fn check(&self) -> Result<()> {
        if !self.can.has(Right::Read) {
            let text = "A key needs `read`. The others are `use`, `comment` and `write`.";
            return Err(Error::invalid("read_needed", text));
        }
        match &self.reach {
            KeyReach::Artifacts { artifacts } if artifacts.len() > MOST_ARTIFACTS => {
                let text = format!("Choose at most {MOST_ARTIFACTS} artifacts, or a project.");
                Err(Error::invalid("too_many_artifacts", text))
            }
            _ => Ok(()),
        }
    }
}

impl ArtifactKey {
    pub fn reaches(&self, artifact: ArtifactId, in_project: Option<ProjectId>) -> bool {
        match &self.reach {
            KeyReach::Artifacts { artifacts } => artifacts.contains(&artifact),
            _ => self.reaches_project(in_project),
        }
    }

    /// Whether it may know a project and everything in it. `None` is what is in no project.
    pub fn reaches_project(&self, asked: Option<ProjectId>) -> bool {
        match &self.reach {
            KeyReach::Everything => true,
            KeyReach::Project { project } => asked == Some(*project),
            KeyReach::Artifacts { .. } => false,
        }
    }

    pub(crate) fn is_use_new(&self, now_ms: i64) -> bool {
        self.last_used_at_ms.is_none_or(|last| !(0..USED_EVERY_MS).contains(&(now_ms - last)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(reach: KeyReach) -> ArtifactKey {
        ArtifactKey {
            id: ArtifactKeyId::generate(),
            name: "Planner".into(),
            reach,
            can: Rights::all(),
            created_at_ms: 0,
            last_used_at_ms: None,
        }
    }

    #[test]
    fn it_reaches_what_the_user_chose() {
        let (one, other) = (ArtifactId::generate(), ArtifactId::generate());
        let (project, another) = (ProjectId::generate(), ProjectId::generate());
        let all = key(KeyReach::Everything);
        assert!(all.reaches(one, None) && all.reaches(other, Some(project)) && all.reaches_project(None));
        let some = key(KeyReach::Project { project });
        assert!(some.reaches(one, Some(project)) && some.reaches_project(Some(project)));
        assert!(!some.reaches(one, None) && !some.reaches(one, Some(another)) && !some.reaches_project(None));
        let chosen = key(KeyReach::Artifacts { artifacts: [one].into() });
        assert!(chosen.reaches(one, None) && chosen.reaches(one, Some(project)));
        assert!(!chosen.reaches(other, None) && !chosen.reaches_project(None));
        assert!(!chosen.reaches_project(Some(project)));
    }

    #[test]
    fn without_a_choice_it_reads_nothing() {
        let new: KeyContent = serde_json::from_str(r#"{ "name": "Planner" }"#).unwrap();
        assert_eq!((new.can.iter().collect::<Vec<_>>(), new.reach), (vec![Right::Read], KeyReach::default()));
        let wrong = |text| serde_json::from_str::<KeyContent>(text).map(|new| new.check().is_ok());
        assert!(!wrong(r#"{ "name": "a", "can": ["write"] }"#).unwrap());
        assert!(!wrong(r#"{ "name": "a", "can": ["reed"] }"#).unwrap());
        assert!(wrong(r#"{ "name": "a", "reach": { "kind": "other" } }"#).is_err());
    }

    #[test]
    fn being_used_is_not_saved_each_time() {
        let used = |last| ArtifactKey { last_used_at_ms: last, ..key(KeyReach::Everything) };
        for (last, now, expected) in
            [(None, 5, true), (Some(5), 6, false), (Some(5), 60_005, true), (Some(5), 4, true)]
        {
            assert_eq!(used(last).is_use_new(now), expected, "{last:?} {now}");
        }
    }
}
