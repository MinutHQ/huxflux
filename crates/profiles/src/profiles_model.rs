//! Named limits, and whether one set allows more than another. Pure.

use std::path::Path;

use huxflux_kernel::{CredentialId, Error, ProfileId, Result, check_name};
use huxflux_policy::{Caller, Scope};
use huxflux_protocol::{AccessLevel, Browser, Host, Limits, Network, RunsIn};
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

/// Where an agent runs, and what it can access there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub runs_in: RunsIn,
    pub level: AccessLevel,
    /// What limited allows. Without one, the built-in one. It has no effect on full access.
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// Only the user can choose `chrome`, for one agent with limited access to its machine.
    #[serde(default)]
    pub browser: Browser,
}

impl Access {
    /// In the user's Chrome, an agent acts as the user. So nobody gets that because of where they work, and nobody who
    /// could go around the rules for it.
    pub(crate) fn check_browser(self, caller: Caller, scope: Scope) -> Result<()> {
        if self.browser != Browser::Chrome {
            return Ok(());
        }
        caller.require_user()?;
        let why = match scope {
            Scope::Default | Scope::Project(_) => "Your Chrome can only be given to one worker at a time.",
            Scope::Agent(_) if self.runs_in != RunsIn::Machine => {
                "Only a worker on the same computer can use your Chrome, and not one in a sandbox."
            }
            Scope::Agent(_) if self.level == AccessLevel::Full => {
                "Choose limited access for a worker that uses your Chrome. With full access, nothing would keep it to \
                 the sites that you allow."
            }
            Scope::Agent(_) => return Ok(()),
        };
        Err(Error::invalid("chrome_refused", why))
    }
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

    pub(crate) fn limits(&self, runs_in: RunsIn, credentials: Vec<Used>) -> Limits {
        let Self { read, change, network, .. } = self.clone();
        let mut limits = Limits { runs_in, network, ..Limits::default() };
        // A sandbox has none of the user's folders.
        if runs_in == RunsIn::Machine {
            (limits.read, limits.change) = (read, change);
        }
        for used in credentials {
            add(&mut limits, used);
        }
        limits
    }
}

/// With full access to a machine, nothing could hide a credential, so only readable ones are added.
pub(crate) fn add(limits: &mut Limits, used: Used) {
    match used {
        Used::Hidden(used) => {
            if !limits.is_unlimited() && !limits.credentials.iter().any(|one| one.id == used.id) {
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

/// The first thing that an agent with `limits` can access and one with `others` can't. Neither level covers the other:
/// full access to a sandbox has none of the user's files, and full access to a machine has no hidden credentials.
pub(crate) fn excess(limits: &Limits, others: &Limits) -> Option<&'static str> {
    // The user gives these one by one, so full access doesn't include them.
    if limits.browser == Browser::Chrome {
        return Some("it would use the user's own Chrome, which only the user can give");
    }
    if limits.browser > others.browser {
        return Some("it would have a browser");
    }
    let has_credentials =
        limits.credentials.iter().all(|used| others.credentials.iter().any(|other| other.id == used.id));
    let has_secrets =
        limits.readable.iter().all(|secret| others.readable.iter().any(|other| other.id == secret.id));
    if !has_credentials || !has_secrets {
        return Some("it could use a password or key that you can't use");
    }
    // A sandbox hides the machine, and each kind is somewhere else.
    if others.runs_in != RunsIn::Machine && limits.runs_in != others.runs_in {
        return Some("it would run outside of your kind of sandbox");
    }
    if others.is_unlimited() {
        return None;
    }
    if limits.is_unlimited() {
        return Some("it would have full access to its machine");
    }
    let is_in =
        |folder: &String, places: &[String]| places.iter().any(|place| Path::new(folder).starts_with(place));
    if !limits.read.iter().all(|folder| is_in(folder, &others.read) || is_in(folder, &others.change))
        || !limits.change.iter().all(|folder| is_in(folder, &others.change))
    {
        return Some("it could open folders that you can't open");
    }
    (!reaches_no_more(&limits.network, &others.network))
        .then_some("it could reach places on the network that you can't reach")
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
    use huxflux_kernel::{AgentId, ConnectionId, ProjectId};
    use huxflux_policy::Subject;
    use huxflux_protocol::{ReadableSecret, UsedCredential};

    use super::*;

    fn limits(runs_in: RunsIn, read: &[&str], change: &[&str], hosts: Option<&[&str]>) -> Limits {
        let folders = |folders: &[&str]| folders.iter().map(ToString::to_string).collect();
        let network = hosts.map_or(Network::Everything, |hosts| {
            Network::Hosts(hosts.iter().map(|host| host.parse().unwrap()).collect())
        });
        Limits { runs_in, read: folders(read), change: folders(change), network, ..Limits::default() }
    }

    fn fits(worker: &Limits, leader: &Limits) -> bool {
        excess(worker, leader).is_none()
    }

    /// Written out by hand, because this is the rule itself. Rows are leaders, and columns are workers in the same order.
    #[test]
    fn every_place_and_level_has_its_answer() {
        use RunsIn::{CloudSandbox, LocalSandbox, Machine};
        let some = |runs_in| limits(runs_in, &[], &[], Some(&["a.dev"]));
        let all = [
            some(Machine),
            limits(Machine, &[], &[], None),
            Limits::full(Machine),
            some(LocalSandbox),
            Limits::full(LocalSandbox),
            some(CloudSandbox),
            Limits::full(CloudSandbox),
        ];
        let expected = ["1001010", "1101111", "1111111", "0001000", "0001100", "0000010", "0000011"];
        for (leader, row) in all.iter().zip(expected) {
            let answers: String =
                all.iter().map(|worker| if fits(worker, leader) { '1' } else { '0' }).collect();
            assert_eq!(answers, row, "{leader:?}");
        }
    }

    #[test]
    fn full_access_includes_no_browser_and_no_secret_in_any_place() {
        for runs_in in [RunsIn::Machine, RunsIn::LocalSandbox, RunsIn::CloudSandbox] {
            let leader = Limits::full(runs_in);
            let secret = ReadableSecret {
                id: CredentialId::generate(),
                version: 1,
                name: "B".into(),
                variable: "KEY".into(),
            };
            let used = UsedCredential {
                id: CredentialId::generate(),
                version: 1,
                name: "A".into(),
                hosts: Vec::new(),
                variables: Vec::new(),
            };
            for level in [AccessLevel::Limited, AccessLevel::Full] {
                let worker = || Limits { runs_in, level, ..Limits::default() };
                assert!(fits(&worker(), &leader));
                assert!(!fits(&Limits { browser: Browser::Own, ..worker() }, &leader));
                assert!(!fits(&Limits { credentials: vec![used.clone()], ..worker() }, &leader));
                assert!(!fits(&Limits { readable: vec![secret.clone()], ..worker() }, &leader));
            }
        }
    }

    #[test]
    fn a_leader_can_not_give_more_than_it_has() {
        use RunsIn::{LocalSandbox, Machine};
        let leader = limits(Machine, &["~/docs"], &["~/code"], Some(&["*.example.com", "a.dev:22"]));
        for (worker, expected) in [
            (leader.clone(), true),
            (limits(Machine, &["~/docs/x", "~/code"], &["~/code/a"], Some(&["b.example.com"])), true),
            (limits(LocalSandbox, &[], &[], Some(&[])), true),
            (limits(Machine, &["~/docs2"], &[], Some(&[])), false),
            (limits(Machine, &[], &["~/docs"], Some(&[])), false),
            (limits(Machine, &[], &[], Some(&["example.com"])), false),
            (limits(Machine, &[], &[], Some(&["a.dev"])), false),
            (limits(Machine, &[], &[], None), false),
        ] {
            assert_eq!(fits(&worker, &leader), expected, "{worker:?}");
        }
        let all = limits(Machine, &[], &[], None);
        assert!(fits(&limits(Machine, &[], &[], Some(&["a.dev"])), &all));
        assert!(!fits(&limits(Machine, &[], &[], Some(&["localhost:5432"])), &all));
        assert!(!fits(&all, &limits(LocalSandbox, &[], &[], None)));
        assert!(fits(&limits(Machine, &["~/x"], &[], None), &Limits::full(Machine)));
    }

    #[test]
    fn a_leader_can_not_give_a_browser_that_it_does_not_have() {
        let with = |browser| Limits { browser, ..Limits::full(RunsIn::Machine) };
        let all = [Browser::None, Browser::Own, Browser::Chrome];
        for (leader, row) in all.into_iter().zip(["100", "110", "110"]) {
            let answers: String =
                all.iter().map(|one| if fits(&with(*one), &with(leader)) { '1' } else { '0' }).collect();
            assert_eq!(answers, row, "{leader:?}");
        }
    }

    #[test]
    fn only_the_user_gives_their_chrome_and_only_to_one_limited_worker_here() {
        let agent = || Scope::Agent(AgentId::generate());
        let chrome = Access { browser: Browser::Chrome, ..Access::default() };
        let leader = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
        assert!(chrome.check_browser(Caller::User, agent()).is_ok());
        for (access, caller, scope) in [
            (chrome, leader, agent()),
            (chrome, Caller::Outside(ConnectionId::generate()), agent()),
            (chrome, Caller::User, Scope::Default),
            (chrome, Caller::User, Scope::Project(ProjectId::generate())),
            (Access { level: AccessLevel::Full, ..chrome }, Caller::User, agent()),
            (Access { runs_in: RunsIn::LocalSandbox, ..chrome }, Caller::User, agent()),
            (Access { runs_in: RunsIn::CloudSandbox, ..chrome }, Caller::User, agent()),
        ] {
            assert!(access.check_browser(caller, scope).is_err(), "{access:?} {caller:?} {scope:?}");
            let own = Access { browser: Browser::Own, ..access };
            assert!(own.check_browser(caller, scope).is_ok());
        }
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
        assert!(fits(&with(&[one]), &with(&[other, one])) && fits(&with(&[]), &with(&[one])));
        assert!(!fits(&with(&[one, other]), &with(&[one])));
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
