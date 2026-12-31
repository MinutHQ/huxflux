//! Named limits, and whether one set allows more than another. Pure.

use std::path::Path;

use huxflux_kernel::{CredentialId, Error, ProfileId, Result, check_name};
use huxflux_protocol::{Host, Isolation, Limits, Network};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::profiles_credentials::Used;

const MOST_ENTRIES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Profile {
    /// Missing for the built-in one, which can't be changed.
    pub id: Option<ProfileId>,
    #[serde(flatten)]
    pub content: ProfileContent,
    /// What it means, for people. One sentence each.
    pub meaning: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileContent {
    pub name: String,
    /// Folders and files that an agent can read, besides its workspace. `~/` is the user's home folder on the
    /// agent's machine. Missing ones are left out.
    #[serde(default)]
    pub read: Vec<String>,
    /// Folders that it can also change.
    #[serde(default)]
    pub change: Vec<String>,
    /// The service of the agent's own harness can always be reached.
    #[serde(default)]
    pub network: Network,
    /// Services that it can use as the user, without seeing the password. This also opens their hosts.
    #[serde(default)]
    pub credentials: Vec<CredentialId>,
}

/// How an agent is limited, and what it can reach then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub isolation: Isolation,
    /// Without one, the built-in one. Without limits, it has no effect.
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// Lets it open web pages in a browser on its machine, to test what it builds. Not the user's own browser.
    #[serde(default)]
    pub browser: bool,
}

/// What applies in a scope, and where that comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccessInfo {
    /// What was chosen for exactly this scope.
    pub chosen: Option<Access>,
    /// What applies now.
    pub applies: Access,
    /// What that means, for people. One sentence each.
    pub meaning: Vec<String>,
}

impl ProfileContent {
    pub(crate) fn checked(self) -> Result<Self> {
        let name = check_name(&self.name)?.to_owned();
        for folder in self.read.iter().chain(&self.change) {
            check_folder(folder)?;
        }
        let hosts = if let Network::Hosts(hosts) = &self.network { hosts.len() } else { 0 };
        if self.read.len() + self.change.len() + self.credentials.len() + hosts > MOST_ENTRIES {
            return Err(Error::invalid(
                "profile_too_large",
                format!("A profile has at most {MOST_ENTRIES} entries."),
            ));
        }
        Ok(Self { name, ..self })
    }

    pub(crate) fn limits(&self, isolation: Isolation, credentials: Vec<Used>) -> Limits {
        let Self { read, change, network, .. } = self.clone();
        let mut limits = Limits { isolation, read, change, network, ..Limits::default() };
        for used in credentials {
            add(&mut limits, used);
        }
        limits
    }
}

/// Without limits, nothing could hide a credential, so only readable ones are added.
pub(crate) fn add(limits: &mut Limits, used: Used) {
    match used {
        Used::Hidden(used) => {
            if limits.isolation != Isolation::AsYou && !limits.credentials.iter().any(|one| one.id == used.id)
            {
                limits.credentials.push(used);
            }
        }
        Used::Readable(secret) => {
            if !limits.readable.iter().any(|one| one.id == secret.id) {
                limits.readable.push(secret);
            }
        }
    }
}

/// The machine checks more, because only it knows which folders it has.
fn check_folder(folder: &str) -> Result<()> {
    let refused = |why: &str| Error::invalid("folder_refused", format!("\"{folder}\" can't be used: {why}"));
    let path = folder.strip_prefix("~/").map_or(folder, |rest| if rest.is_empty() { "" } else { folder });
    if path.is_empty() || matches!(path, "/" | "~") {
        return Err(refused("it holds everything of the user. Choose a folder in it."));
    }
    if !(folder.starts_with("~/") || folder.starts_with('/')) || folder.split('/').any(|part| part == "..") {
        return Err(refused("write its full path, or start it with ~/."));
    }
    Ok(())
}

/// Whether an agent with `limits` can reach nothing that one with `others` can't.
pub(crate) fn is_within(limits: &Limits, others: &Limits) -> bool {
    // The user turns it on, also for agents without limits.
    if limits.browser && !others.browser {
        return false;
    }
    if others.isolation == Isolation::AsYou {
        return true;
    }
    let is_kept = match others.isolation {
        Isolation::AsYou | Isolation::Restricted => limits.isolation != Isolation::AsYou,
        // Sandboxes hide more of the machine than a restricted process.
        Isolation::LocalSandbox | Isolation::CloudSandbox => limits.isolation == others.isolation,
    };
    let is_in =
        |folder: &String, places: &[String]| places.iter().any(|place| Path::new(folder).starts_with(place));
    is_kept
        && limits.read.iter().all(|folder| is_in(folder, &others.read) || is_in(folder, &others.change))
        && limits.change.iter().all(|folder| is_in(folder, &others.change))
        && reaches_no_more(&limits.network, &others.network)
        && limits.credentials.iter().all(|used| others.credentials.iter().any(|other| other.id == used.id))
        && limits.readable.iter().all(|secret| others.readable.iter().any(|other| other.id == secret.id))
}

fn reaches_no_more(network: &Network, other: &Network) -> bool {
    match (network, other) {
        (Network::Nothing, _) | (Network::Everything, Network::Everything) => true,
        // Everything means the internet, and not what is in the user's own network.
        (Network::Hosts(hosts), Network::Everything) => !hosts.iter().any(Host::is_local),
        (Network::Hosts(hosts), Network::Hosts(others)) => {
            hosts.iter().all(|host| others.iter().any(|other| host.is_within(other)))
        }
        (Network::Hosts(hosts), Network::Nothing) => hosts.is_empty(),
        (Network::Everything, _) => false,
    }
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::UsedCredential;

    use super::*;

    fn limits(isolation: Isolation, read: &[&str], change: &[&str], hosts: Option<&[&str]>) -> Limits {
        let folders = |folders: &[&str]| folders.iter().map(ToString::to_string).collect();
        let network = hosts.map_or(Network::Everything, |hosts| {
            Network::Hosts(hosts.iter().map(|host| host.parse().unwrap()).collect())
        });
        Limits { isolation, read: folders(read), change: folders(change), network, ..Limits::default() }
    }

    #[test]
    fn a_leader_can_not_give_more_than_it_has() {
        use Isolation::{AsYou, LocalSandbox, Restricted};
        let leader = limits(Restricted, &["~/docs"], &["~/code"], Some(&["*.example.com", "a.dev:22"]));
        for (worker, expected) in [
            (leader.clone(), true),
            (limits(Restricted, &["~/docs/x", "~/code"], &["~/code/a"], Some(&["b.example.com"])), true),
            (limits(LocalSandbox, &[], &[], Some(&[])), true),
            (limits(AsYou, &[], &[], Some(&[])), false),
            (limits(Restricted, &["~/docs2"], &[], Some(&[])), false),
            (limits(Restricted, &[], &["~/docs"], Some(&[])), false),
            (limits(Restricted, &[], &[], Some(&["example.com"])), false),
            (limits(Restricted, &[], &[], Some(&["a.dev"])), false),
            (limits(Restricted, &[], &[], None), false),
        ] {
            assert_eq!(is_within(&worker, &leader), expected, "{worker:?}");
        }
        let all = limits(Restricted, &[], &[], None);
        assert!(is_within(&limits(Restricted, &[], &[], Some(&["a.dev"])), &all));
        assert!(!is_within(&limits(Restricted, &[], &[], Some(&["localhost:5432"])), &all));
        assert!(!is_within(&all, &limits(LocalSandbox, &[], &[], None)));
        assert!(is_within(&limits(AsYou, &["~/x"], &[], None), &Limits::as_you()));
    }

    #[test]
    fn a_leader_can_not_give_a_browser_that_it_does_not_have() {
        let with = |browser| Limits { browser, ..Limits::as_you() };
        assert!(is_within(&with(true), &with(true)) && is_within(&with(false), &with(true)));
        assert!(!is_within(&with(true), &with(false)));
    }

    #[test]
    fn a_leader_can_not_give_a_credential_that_it_can_not_use() {
        let with = |ids: &[CredentialId]| {
            let used = |id: &CredentialId| UsedCredential {
                id: *id,
                version: 1,
                name: "A".into(),
                hosts: Vec::new(),
                variables: Vec::new(),
            };
            Limits { credentials: ids.iter().map(used).collect(), ..Limits::default() }
        };
        let (one, other) = (CredentialId::generate(), CredentialId::generate());
        assert!(is_within(&with(&[one]), &with(&[other, one])) && is_within(&with(&[]), &with(&[one])));
        assert!(!is_within(&with(&[one, other]), &with(&[one])));
    }

    #[test]
    fn a_profile_names_folders_that_can_be_meant() {
        let with = |folder: &str| ProfileContent {
            name: " A ".into(),
            read: vec![folder.into()],
            ..ProfileContent::default()
        };
        assert_eq!(with("~/docs").checked().unwrap().name, "A");
        assert!(with("/srv/data").checked().is_ok());
        for folder in ["", "/", "~", "~/", "docs", "~/a/../..", "~other/x"] {
            assert_eq!(with(folder).checked().unwrap_err().code(), "folder_refused", "{folder}");
        }
        let many =
            ProfileContent { name: "A".into(), read: vec!["~/a".into(); 501], ..ProfileContent::default() };
        assert_eq!(many.checked().unwrap_err().code(), "profile_too_large");
    }
}
