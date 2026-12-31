//! Where new work goes, from what the outside agent named and what it may use.

use huxflux_access::Rights;
use huxflux_kernel::{Error, MachineId, RepositoryId, Result};
use huxflux_machines::machines;
use huxflux_workspaces::repositories;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::connections_model::NewRequest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) repository: Option<RepositoryId>,
    pub(crate) machine: MachineId,
    pub(crate) harness: String,
}

/// Everything that can be chosen, with the names that the user gave them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choices {
    repositories: Vec<Named<RepositoryId>>,
    machines: Vec<Known>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Named<T> {
    id: T,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    machine: Named<MachineId>,
    connected: bool,
    harnesses: Vec<String>,
}

/// Without a name, the only one. An unclear choice is refused, so that nothing happens in the wrong place.
fn pick<'a, T: ToString>(all: &'a [Named<T>], wanted: Option<&str>, what: &str) -> Result<&'a Named<T>> {
    let names = || all.iter().map(|one| one.name.as_str()).collect::<Vec<_>>().join(", ");
    let found: Vec<_> = match wanted {
        Some(wanted) => all.iter().filter(|one| one.name == wanted || one.id.to_string() == wanted).collect(),
        None => all.iter().collect(),
    };
    match (found.as_slice(), wanted) {
        ([one], _) => Ok(one),
        ([], Some(_)) => {
            Err(Error::denied("not_allowed", format!("You may not use this {what}. You have: {}.", names())))
        }
        ([], None) => Err(Error::denied("not_allowed", format!("You have no {what} to use."))),
        (_, Some(_)) => {
            Err(Error::invalid("unclear", format!("More than one {what} has this name. Use the ID.")))
        }
        (_, None) => Err(Error::invalid("unclear", format!("Say which {what}: {}.", names()))),
    }
}

impl Choices {
    pub(crate) fn read(connection: &Connection, rights: &Rights) -> Result<Self> {
        let mine = repositories(connection)?.into_iter().filter(|one| rights.repositories.contains(&one.id));
        let known = machines(connection)?.into_iter().filter(|one| rights.machines.contains(&one.id));
        let known = known.map(|one| Known {
            machine: Named { id: one.id, name: one.name },
            // A paused one wakes when it gets work.
            connected: one.connected || one.asleep,
            harnesses: {
                let installed = one.harnesses.into_iter().filter(|harness| harness.installed);
                installed.map(|harness| harness.name).filter(|name| rights.harnesses.contains(name)).collect()
            },
        });
        Ok(Self {
            repositories: mine.map(|one| Named { id: one.id, name: one.name }).collect(),
            machines: known.collect(),
        })
    }

    pub(crate) fn place(&self, new: &NewRequest, rights: &Rights) -> Result<Place> {
        let repository = match &new.repository {
            None if self.repositories.is_empty() => None,
            wanted => Some(pick(&self.repositories, wanted.as_deref(), "repository")?.id),
        };
        let machines: Vec<_> = self.machines.iter().map(|one| one.machine.clone()).collect();
        let machine = pick(&machines, new.machine.as_deref(), "machine")?.id;
        let known = self.machines.iter().find(|one| one.machine.id == machine);
        // One that has never connected hasn't said yet what it has.
        let installed = known.map(|one| one.harnesses.clone()).filter(|all| !all.is_empty());
        let usable = installed.unwrap_or_else(|| rights.harnesses.iter().cloned().collect());
        let usable: Vec<_> = usable.into_iter().map(|name| Named { id: name.clone(), name }).collect();
        let harness = pick(&usable, new.harness.as_deref(), "coding agent")?.name.clone();
        Ok(Place { repository, machine, harness })
    }

    pub(crate) fn described(&self) -> Value {
        let machine = |one: &Known| json!({ "name": one.machine.name, "connected": one.connected, "harnesses": one.harnesses });
        json!({
            "repositories": self.repositories.iter().map(|one| &one.name).collect::<Vec<_>>(),
            "machines": self.machines.iter().map(machine).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use huxflux_profiles::Access;

    use super::*;

    #[test]
    fn a_choice_is_never_guessed() {
        let named = |name: &str| Named { id: format!("id-{name}"), name: name.into() };
        let two = [named("app"), named("web")];
        let code = |all: &[Named<String>], wanted| match pick(all, wanted, "repository") {
            Ok(one) => one.name.clone(),
            Err(error) => error.code().to_owned(),
        };
        assert_eq!(code(&two, Some("web")), "web");
        assert_eq!(code(&two, Some("id-app")), "app");
        assert_eq!(code(&two, None), "unclear");
        assert_eq!(code(&two, Some("other")), "not_allowed");
        assert_eq!(code(&two[..1], None), "app");
        assert_eq!(code(&[], None), "not_allowed");
        let twins = [named("app"), Named { id: "id-2".into(), name: "app".into() }];
        assert_eq!(code(&twins, Some("app")), "unclear");
        assert_eq!(code(&twins, Some("id-2")), "app");
    }

    #[test]
    fn without_repositories_the_work_gets_an_empty_folder() {
        let (machine, one) = (MachineId::generate(), "one".to_owned());
        let rights = Rights {
            repositories: BTreeSet::new(),
            machines: BTreeSet::from([machine]),
            harnesses: BTreeSet::from([one.clone(), "two".into()]),
            access: Access::default(),
            workers: 1,
            tokens: 1,
            projects: false,
            answers_permissions: false,
            callbacks: BTreeSet::new(),
        };
        let known = |harnesses| Choices {
            repositories: Vec::new(),
            machines: vec![Known {
                machine: Named { id: machine, name: "home".into() },
                connected: true,
                harnesses,
            }],
        };
        let expected = Place { repository: None, machine, harness: one.clone() };
        assert_eq!(known(vec![one.clone()]).place(&NewRequest::default(), &rights).unwrap(), expected);
        let unclear = known(Vec::new()).place(&NewRequest::default(), &rights).unwrap_err();
        assert_eq!(unclear.code(), "unclear");
        let named = NewRequest { harness: Some(one), ..NewRequest::default() };
        assert_eq!(known(Vec::new()).place(&named, &rights).unwrap(), expected);
        let far = NewRequest { repository: Some("app".into()), ..NewRequest::default() };
        assert_eq!(known(Vec::new()).place(&far, &rights).unwrap_err().code(), "not_allowed");
    }
}
