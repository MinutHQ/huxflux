//! Who sees which versions. Anything else must look as if it doesn't exist.

use huxflux_commonartifacts::{Audience, Right, Rights};
use huxflux_kernel::ArtifactKeyId;
use huxflux_policy::Subject;

use crate::artifacts_model::{Artifact, Origin};

/// What the user gave an agent or its project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Given {
    Read,
    Write,
}

/// How far someone gets with one artifact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The versions that agents of this hub made.
    pub(crate) own: bool,
    /// The versions that came from elsewhere.
    pub(crate) foreign: bool,
    pub(crate) write: bool,
}

impl Reach {
    pub(crate) const ALL: Self = Self { own: true, foreign: true, write: true };

    /// Agents share what was made in their project. What came from elsewhere needs both the user, who gave it to
    /// them, and its home, which allows agents.
    pub(crate) fn of(subject: Subject, artifact: &Artifact, given: Option<Given>) -> Self {
        let is_in_project = subject.project.is_some() && subject.project == artifact.project;
        // One that came from elsewhere can also be in a project. That alone gives it to nobody.
        let is_ours = artifact.agent.is_some_and(|maker| maker == subject.agent || is_in_project);
        let allowed = allowed_by_homes(artifact);
        let may = |right| given.is_some() && allowed.has(right);
        let can_change = artifact.origin == Origin::Elsewhere || may(Right::Write);
        Self {
            own: is_ours || given.is_some(),
            foreign: may(Right::Read),
            write: is_ours || (given == Some(Given::Write) && can_change),
        }
    }

    pub(crate) fn sees(self, is_foreign: bool) -> bool {
        if is_foreign { self.foreign } else { self.own }
    }
}

/// What every home that a version came from allows agents.
pub(crate) fn allowed_by_homes(artifact: &Artifact) -> Rights {
    let other = artifact.home_agents.clone();
    let allowed = match artifact.origin {
        Origin::Received => artifact.agents.and(&other.unwrap_or_else(Rights::all)),
        Origin::Here => other.unwrap_or_else(Rights::all),
        Origin::Elsewhere => other.unwrap_or_default(),
    };
    allowed.usable()
}

/// What the user may do over the protocol with an artifact of this hub, or their agents in `system`.
pub(crate) fn rights(audience: Audience, system: Option<ArtifactKeyId>, artifact: &Artifact) -> Rights {
    match audience {
        // The hub has one user.
        Audience::Person => Rights::all(),
        // What came from another home stays under its rules.
        Audience::Agent => {
            let is_pushed = system.is_some() && system == artifact.pushed_by;
            let at_first = Rights::of_agents_at_first(&Rights::all(), is_pushed);
            let agents = if is_pushed { &at_first } else { &artifact.agents };
            agents.and(artifact.home_agents.as_ref().unwrap_or(&Rights::all())).usable()
        }
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{AgentId, ArtifactId, ProjectId};

    use super::*;

    fn artifact(agent: Option<AgentId>, project: Option<ProjectId>) -> Artifact {
        Artifact {
            id: ArtifactId::generate(),
            number: 1,
            kind: "html".into(),
            title: "a".into(),
            agent,
            project,
            origin: if agent.is_some() { Origin::Here } else { Origin::Elsewhere },
            agents: Rights::default(),
            pushed_by: None,
            home_agents: None,
            version: 1,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    #[test]
    fn agents_see_their_own_and_those_of_their_project() {
        let (maker, other) = (AgentId::generate(), AgentId::generate());
        let (here, elsewhere) = (Some(ProjectId::generate()), Some(ProjectId::generate()));
        for (agent, project, made_in, expected) in [
            (maker, None, None, true),
            (maker, elsewhere, here, true),
            (other, here, here, true),
            (other, elsewhere, here, false),
            (other, None, here, false),
            (other, None, None, false),
        ] {
            let reach = Reach::of(Subject { agent, project }, &artifact(Some(maker), made_in), None);
            assert_eq!(reach, Reach { own: expected, foreign: false, write: expected }, "{project:?}");
        }
    }

    #[test]
    fn what_came_from_elsewhere_needs_the_user_and_its_home() {
        let project = Some(ProjectId::generate());
        let subject = Subject { agent: AgentId::generate(), project };
        for (origin, home, given, foreign, write) in [
            (Origin::Elsewhere, vec![], None, false, false),
            (Origin::Elsewhere, vec![Right::Read], None, false, false),
            (Origin::Elsewhere, vec![], Some(Given::Read), false, false),
            (Origin::Elsewhere, vec![Right::Write], Some(Given::Read), false, false),
            (Origin::Elsewhere, vec![Right::Read], Some(Given::Read), true, false),
            (Origin::Elsewhere, vec![Right::Read], Some(Given::Write), true, true),
            (Origin::Received, vec![Right::Read], Some(Given::Write), true, false),
            (Origin::Received, vec![Right::Read, Right::Write], Some(Given::Write), true, true),
            (Origin::Received, vec![Right::Read, Right::Write], Some(Given::Read), true, false),
            (Origin::Received, vec![Right::Read, Right::Write], None, false, false),
        ] {
            let home_rights: Rights = home.iter().copied().collect();
            let mut one = Artifact { origin, ..artifact(None, project) };
            match origin {
                Origin::Received => one.agents = home_rights,
                _ => one.home_agents = Some(home_rights),
            }
            let reach = Reach::of(subject, &one, given);
            assert_eq!((reach.foreign, reach.write), (foreign, write), "{origin:?} {home:?} {given:?}");
        }
        let ours = artifact(Some(subject.agent), project);
        assert!(!Reach::of(subject, &ours, None).foreign, "a newer version from elsewhere");
    }

    #[test]
    fn agents_in_other_systems_start_with_nothing_unless_theirs_pushed_it() {
        let system = Some(ArtifactKeyId::generate());
        let mut one = artifact(Some(AgentId::generate()), None);
        assert!(rights(Audience::Agent, None, &one).is_empty(), "nobody pushed it");
        one.pushed_by = system;
        assert_eq!(rights(Audience::Agent, system, &one), [Right::Read, Right::Write].into_iter().collect());
        one.pushed_by = Some(ArtifactKeyId::generate());
        assert!(rights(Audience::Agent, system, &one).is_empty());
        assert_eq!(rights(Audience::Person, system, &one), Rights::all());
        one.agents = [Right::Write].into_iter().collect();
        assert!(
            rights(Audience::Agent, system, &one).is_empty(),
            "without reading, the rest is worth nothing"
        );
        one.agents = Rights::all();
        assert_eq!(rights(Audience::Agent, system, &one), Rights::all());
        one.home_agents = Some(Rights::default());
        assert!(
            rights(Audience::Agent, system, &one).is_empty(),
            "part of it came from a home that doesn't allow them"
        );
    }
}
