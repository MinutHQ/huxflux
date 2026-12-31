//! Who may see and change which task. Pure.

use huxflux_kernel::{AgentId, ConnectionId, Error, ProjectId, RepositoryId, Result};

use crate::tasks_model::{TaskRecord, task_not_found};

/// Who is calling, as the hub knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    User,
    /// It has only the tasks that it created itself.
    Outside(ConnectionId),
    Agent {
        agent: AgentId,
        leads: bool,
        project: Option<ProjectId>,
        repository: Option<RepositoryId>,
    },
}

impl Who {
    pub(crate) fn sees(self, task: &TaskRecord) -> bool {
        let (agent, project, repository) = match self {
            Self::User => return true,
            Self::Outside(id) => return task.created_by == id.to_string(),
            Self::Agent { agent, project, repository, .. } => (agent, project, repository),
        };
        let same_project = project.is_some() && task.project == project;
        let same_repository =
            task.project.is_none() && repository.is_some() && task.fields.repository == repository;
        self.works_on(task) || task.created_by == agent.to_string() || same_project || same_repository
    }

    /// Change, order, assign and close.
    pub(crate) fn manages(self, task: &TaskRecord) -> bool {
        match self {
            Self::User => true,
            Self::Outside(_) => self.sees(task),
            Self::Agent { leads, project, .. } => leads && project.is_some() && task.project == project,
        }
    }

    pub(crate) fn works_on(self, task: &TaskRecord) -> bool {
        matches!(self, Self::Agent { agent, .. } if task.fields.worker == Some(agent))
    }

    pub(crate) fn must_manage(self, task: &TaskRecord) -> Result<()> {
        self.must(task, self.manages(task))
    }

    /// For what a worker may do with its own task.
    pub(crate) fn must_take_part(self, task: &TaskRecord) -> Result<()> {
        self.must(task, self.manages(task) || self.works_on(task))
    }

    /// Starting a worker there is up to the policy.
    pub(crate) fn must_choose_repositories(self) -> Result<()> {
        match self {
            Self::User | Self::Outside(_) | Self::Agent { leads: true, .. } => Ok(()),
            Self::Agent { .. } => {
                Err(Error::denied("leaders_only", "Only leaders can choose another repository."))
            }
        }
    }

    fn must(self, task: &TaskRecord, may: bool) -> Result<()> {
        match may {
            true => Ok(()),
            false if self.sees(task) => {
                Err(Error::denied("not_your_task", "You can't change this task, because it isn't yours."))
            }
            // As if it didn't exist, so that nothing is given away.
            false => Err(task_not_found()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use huxflux_kernel::TaskId;

    use super::*;
    use crate::{tasks_model::Fields, tasks_state::Stage};

    fn task(
        project: Option<ProjectId>,
        repository: Option<RepositoryId>,
        worker: Option<AgentId>,
    ) -> TaskRecord {
        TaskRecord {
            id: TaskId::generate(),
            number: 1,
            project,
            created_by: "user".into(),
            created_at_ms: 0,
            fields: Fields {
                title: "x".into(),
                text: String::new(),
                link: None,
                repository,
                choice: None,
                depends_on: BTreeSet::new(),
                gates: Vec::new(),
                stage: Stage::Working,
                worker,
                blocked: None,
            },
        }
    }

    #[test]
    fn agents_reach_only_what_their_role_allows() {
        let agent = AgentId::generate();
        let (ours, theirs) = (Some(ProjectId::generate()), Some(ProjectId::generate()));
        let (here, there) = (Some(RepositoryId::generate()), Some(RepositoryId::generate()));
        let own = Some(agent);
        let worker = Who::Agent { agent, leads: false, project: ours, repository: here };
        let leader = Who::Agent { agent, leads: true, project: ours, repository: here };
        let alone = Who::Agent { agent, leads: false, project: None, repository: None };
        // Whether it sees, manages and takes part.
        for (who, task, expected) in [
            (worker, task(ours, there, None), [true, false, false]),
            (worker, task(ours, there, own), [true, false, true]),
            (worker, task(theirs, here, None), [false, false, false]),
            (worker, task(None, here, None), [true, false, false]),
            (worker, task(None, there, None), [false, false, false]),
            (worker, task(None, None, None), [false, false, false]),
            (leader, task(ours, None, None), [true, true, true]),
            (leader, task(theirs, here, None), [false, false, false]),
            (leader, task(None, here, None), [true, false, false]),
            (alone, task(None, None, None), [false, false, false]),
            (alone, task(None, None, own), [true, false, true]),
            (Who::User, task(theirs, None, None), [true, true, true]),
        ] {
            let found = [who.sees(&task), who.manages(&task), who.must_take_part(&task).is_ok()];
            assert_eq!(found, expected, "{who:?} {task:?}");
        }
        let connection = ConnectionId::generate();
        let outside = Who::Outside(connection);
        let theirs_only = TaskRecord { created_by: connection.to_string(), ..task(None, here, None) };
        assert!(outside.sees(&theirs_only) && outside.manages(&theirs_only));
        assert!(!outside.sees(&task(None, here, None)) && !outside.manages(&task(ours, here, own)));
        let created = TaskRecord { created_by: agent.to_string(), ..task(None, None, None) };
        assert!(alone.sees(&created) && !alone.manages(&created));
    }

    #[test]
    fn a_task_out_of_sight_seems_not_to_exist() {
        let who = Who::Agent {
            agent: AgentId::generate(),
            leads: true,
            project: None,
            repository: Some(RepositoryId::generate()),
        };
        let Who::Agent { repository, .. } = who else { panic!() };
        assert_eq!(who.must_manage(&task(None, repository, None)).unwrap_err().code(), "not_your_task");
        assert_eq!(who.must_manage(&task(None, None, None)).unwrap_err().code(), "task_not_found");
    }
}
