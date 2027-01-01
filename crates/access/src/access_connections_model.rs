//! What an agent system outside Huxflux may do. Pure.

use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, ConnectionId, Error, FileHash, MachineId, RepositoryId, Result};
use huxflux_profiles::Access;
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

const MOST_CALLBACKS: usize = 20;

/// Everything that it starts stays within these, also what its agents start in turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Rights {
    /// Where its workers may work. Besides these, a worker can get an empty folder.
    pub repositories: BTreeSet<RepositoryId>,
    pub machines: BTreeSet<MachineId>,
    pub harnesses: BTreeSet<String>,
    /// What its agents can reach.
    pub access: Access,
    /// How many of its agents can work at once.
    pub workers: u32,
    /// How many tokens its agents can use altogether, without those read from the prompt cache.
    pub tokens: u64,
    /// Lets it start projects, whose leaders start workers themselves.
    #[serde(default)]
    pub projects: bool,
    /// Lets it allow in your name what its agents ask permission for. Otherwise only you can.
    #[serde(default)]
    pub answers_permissions: bool,
    /// Where it may ask to be told about its work. Any path below one of these is fine.
    #[serde(default)]
    #[schema(value_type = Vec<String>)]
    pub callbacks: BTreeSet<Url>,
}

/// An agent of another system, which has a key of its own. Everything that comes with this key counts as its words,
/// whoever uses it there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct OutsideAgent {
    pub id: ConnectionId,
    pub name: String,
    /// Load it from `/v1/files/{hash}`.
    pub picture: Option<FileHash>,
    /// It can't write anywhere. Work that it started goes on.
    pub muted: bool,
    /// The chats where it can't write.
    pub muted_in: Vec<AgentId>,
    pub rights: Rights,
    pub created_at_ms: i64,
}

impl Rights {
    pub(crate) fn check(&self) -> Result<()> {
        if self.callbacks.len() > MOST_CALLBACKS {
            return Err(Error::invalid("too_many_callbacks", "Name at most 20 addresses to call back."));
        }
        if let Some(open) = self.callbacks.iter().find(|address| !is_callback(address)) {
            let text = format!("{open} can't be called back. Use an https address without a password.");
            return Err(Error::invalid("invalid_callback", text));
        }
        Ok(())
    }

    pub fn check_repository(&self, repository: Option<RepositoryId>) -> Result<()> {
        match repository {
            Some(id) if !self.repositories.contains(&id) => {
                Err(Error::denied("repository_not_allowed", "You may not work in this repository."))
            }
            _ => Ok(()),
        }
    }

    pub fn check_place(&self, machine: MachineId, harness: &str) -> Result<()> {
        if !self.machines.contains(&machine) {
            return Err(Error::denied("machine_not_allowed", "You may not use this machine."));
        }
        if !self.harnesses.contains(harness) {
            return Err(Error::denied("harness_not_allowed", "You may not use this coding agent."));
        }
        Ok(())
    }

    /// Compares whole parts of the path, so that `/a` doesn't also allow `/ab`.
    pub fn may_call(&self, address: &Url) -> bool {
        is_callback(address)
            && self.callbacks.iter().any(|allowed| {
                let below = allowed.path().trim_end_matches('/');
                let rest = address.path().strip_prefix(below);
                allowed.origin() == address.origin()
                    && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }
}

fn is_callback(address: &Url) -> bool {
    huxflux_kernel::is_protected(address)
        && address.username().is_empty()
        && address.password().is_none()
        && address.fragment().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rights(callbacks: &[&str]) -> Rights {
        Rights {
            repositories: BTreeSet::new(),
            machines: BTreeSet::new(),
            harnesses: BTreeSet::from(["one".into()]),
            access: Access::default(),
            workers: 1,
            tokens: 1,
            projects: false,
            answers_permissions: false,
            callbacks: callbacks.iter().map(|address| address.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn what_was_not_named_is_not_allowed() {
        let (repository, machine) = (RepositoryId::generate(), MachineId::generate());
        let none = rights(&[]);
        assert!(none.check_repository(None).is_ok(), "an empty folder shows nothing");
        assert_eq!(none.check_repository(Some(repository)).unwrap_err().code(), "repository_not_allowed");
        assert_eq!(none.check_place(machine, "one").unwrap_err().code(), "machine_not_allowed");
        let some = Rights {
            repositories: BTreeSet::from([repository]),
            machines: BTreeSet::from([machine]),
            ..none
        };
        assert!(some.check_repository(Some(repository)).is_ok() && some.check_place(machine, "one").is_ok());
        assert_eq!(some.check_place(machine, "two").unwrap_err().code(), "harness_not_allowed");
    }

    #[test]
    fn it_is_called_back_only_at_addresses_that_the_user_named() {
        let rights = rights(&["https://a.dev/hooks", "https://b.dev:8443/"]);
        for (address, expected) in [
            ("https://a.dev/hooks", true),
            ("https://a.dev/hooks/7?x=1", true),
            ("https://a.dev/hooks2", false),
            ("https://a.dev/hooks/../other", false),
            ("https://a.dev/", false),
            ("http://a.dev/hooks", false),
            ("https://a.dev:444/hooks", false),
            ("https://b.dev:8443/any", true),
            ("https://b.dev/any", false),
            ("https://a.dev@evil.dev/hooks", false),
            ("https://me:you@a.dev/hooks", false),
        ] {
            assert_eq!(rights.may_call(&address.parse().unwrap()), expected, "{address}");
        }
    }

    #[test]
    fn an_address_that_others_can_read_is_refused() {
        for (address, expected) in [
            ("https://a.dev", true),
            ("http://localhost:3000/x", true),
            ("http://a.dev", false),
            ("https://me:you@a.dev", false),
            ("ftp://a.dev", false),
        ] {
            assert_eq!(rights(&[address]).check().is_ok(), expected, "{address}");
        }
    }
}
