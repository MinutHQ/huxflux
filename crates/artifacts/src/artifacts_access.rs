use huxflux_policy::Caller;

use crate::artifacts_model::Artifact;

/// Agents share what was made in their project. Anything else must look as if it doesn't exist.
pub(crate) fn sees(caller: Caller, artifact: &Artifact) -> bool {
    match caller {
        Caller::User => true,
        // It isn't known here for whom an agent works.
        Caller::Outside(_) => false,
        Caller::Agent(subject) => {
            subject.agent == artifact.agent
                || (subject.project.is_some() && subject.project == artifact.project)
        }
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{AgentId, ArtifactId, ProjectId};
    use huxflux_policy::Subject;

    use super::*;

    #[test]
    fn agents_see_their_own_and_those_of_their_project() {
        let (maker, other) = (AgentId::generate(), AgentId::generate());
        let (here, elsewhere) = (Some(ProjectId::generate()), Some(ProjectId::generate()));
        let artifact = |project| Artifact {
            id: ArtifactId::generate(),
            number: 1,
            kind: "html".into(),
            title: "a".into(),
            agent: maker,
            project,
            version: 1,
            created_at_ms: 0,
            updated_at_ms: 0,
        };
        let agent = |agent, project| Caller::Agent(Subject { agent, project });
        for (caller, project, expected) in [
            (Caller::User, None, true),
            (agent(maker, None), None, true),
            (agent(maker, elsewhere), here, true),
            (agent(other, here), here, true),
            (agent(other, elsewhere), here, false),
            (agent(other, None), here, false),
            (agent(other, None), None, false),
        ] {
            assert_eq!(sees(caller, &artifact(project)), expected, "{caller:?} {project:?}");
        }
    }
}
