use huxflux_kernel::{Error, MachineId, ProfileId, Result, SandboxId, check_name};
use huxflux_protocol::{Ability, Isolation, Limits, Network};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::sandboxes_kind::Abilities;

const LONGEST_IMAGE: usize = 500;
pub(crate) const MINUTE: i64 = 60_000;
/// For a sandbox that costs money, if the user chooses nothing else.
const USUAL_MINUTES: u32 = 4 * 60;
/// How long before its end the user hears about it.
const WARNING: i64 = 10 * MINUTE;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Sandbox {
    pub id: SandboxId,
    /// Where its agents run.
    pub machine: MachineId,
    pub name: String,
    pub kind: String,
    pub image: String,
    /// What can be reached from inside. Without one, the built-in profile.
    pub profile: Option<ProfileId>,
    /// Whether the user wants it to run.
    pub is_wanted: bool,
    pub is_running: bool,
    /// What is wrong with it, such as why it doesn't run although it should.
    pub problem: Option<String>,
    /// The most minutes that it runs after each start by the user. Missing if there is no end.
    pub minutes: Option<u32>,
    /// Since when it runs, in Unix milliseconds.
    pub since_ms: Option<i64>,
    /// When it is stopped. Starting it again before that moves this on.
    pub ends_at_ms: Option<i64>,
    pub stage: Stage,
    /// Nothing was in it that would be lost, when it was last stopped.
    pub is_saved: bool,
    /// Work in it would be lost now, and why it can't be saved. The user should do something.
    pub at_risk: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = SandboxStage)]
pub enum Stage {
    Usual,
    /// It ends within minutes.
    Ending,
    /// It was stopped because its time was over.
    Over,
    /// The user deleted it. It goes once its work is saved, or else stays and says why in `at_risk`.
    Leaving,
    /// The user deleted it, but something of it can still be there and cost money.
    Removed,
}

/// Something that this hub made, but knows nothing about, such as after it was restored from an old copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = UnknownSandbox)]
pub struct Unknown {
    pub id: SandboxId,
    pub kind: String,
    pub fate: Fate,
    pub is_there: bool,
    pub is_running: bool,
    /// Since when it runs, in Unix milliseconds.
    pub since_ms: Option<i64>,
    /// Why it couldn't be deleted. It may cost money.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = UnknownSandboxFate)]
pub enum Fate {
    /// The user hasn't said yet what should happen with it.
    Undecided,
    /// The user wants it left alone.
    Kept,
    /// The user deleted it.
    Deleted,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSandbox {
    pub name: String,
    pub kind: String,
    /// What it starts from. Needs the coding agents and tools that are to be used in it.
    pub image: String,
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// The most minutes that it runs. One that costs money always has an end, by default after four hours.
    #[serde(default)]
    pub minutes: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SandboxKind)]
pub struct KindInfo {
    pub name: String,
    pub title: String,
    /// Why it doesn't work here, and what to do.
    pub problem: Option<String>,
    /// Which agents can work in it: those with this way to limit them. At a cloud service, it costs money while it runs.
    pub isolation: Isolation,
    /// What it can't do, for people. Show it before one is made.
    pub cannot: Vec<String>,
    pub longest_minutes: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Sandboxes)]
pub struct Overview {
    pub kinds: Vec<KindInfo>,
    pub sandboxes: Vec<Sandbox>,
    /// Those that this hub finds but doesn't know. They can hold work and cost money.
    pub unknown: Vec<Unknown>,
}

impl NewSandbox {
    pub(crate) fn checked(self) -> Result<Self> {
        let (name, image) = (check_name(&self.name)?.to_owned(), self.image.trim().to_owned());
        // One that starts with a dash would be read as an option.
        let is_name = image.starts_with(|first: char| first.is_ascii_alphanumeric())
            && image.chars().all(|c| c.is_ascii_alphanumeric() || "._-/:@".contains(c));
        if !is_name || image.len() > LONGEST_IMAGE {
            return Err(Error::invalid("invalid_image", "This is not the name of an image."));
        }
        Ok(Self { name, image, ..self })
    }
}

impl Sandbox {
    /// What the passing of time changes. The user stays in charge: a new start moves the end on.
    pub(crate) fn at(self, now: i64) -> Self {
        let Some(end) = self.ends_at_ms.filter(|_| self.is_wanted) else { return self };
        if now >= end {
            let stage = if self.stage == Stage::Leaving { Stage::Leaving } else { Stage::Over };
            return Self { is_wanted: false, stage, ..self };
        }
        // A delete goes on.
        let is_near = now >= end - WARNING && self.stage == Stage::Usual;
        let stage = if is_near { Stage::Ending } else { self.stage };
        Self { stage, ..self }
    }

    /// Set before the first try, so that nothing extends it by accident.
    pub(crate) fn with_end(self, now: i64) -> Self {
        let end = self.minutes.map(|minutes| now + i64::from(minutes) * MINUTE);
        Self { ends_at_ms: self.ends_at_ms.or(end), ..self }
    }
}

impl Abilities {
    /// How long one runs at most.
    pub(crate) fn minutes(&self, wanted: Option<u32>) -> Result<Option<u32>> {
        let longest = self.longest_minutes.unwrap_or(u32::MAX);
        let Some(minutes) = wanted.or(self.is_away().then(|| USUAL_MINUTES.min(longest))) else {
            return Ok(None);
        };
        if minutes == 0 || minutes > longest {
            let text =
                format!("Choose between 1 and {longest} minutes. That is the most this service allows.");
            return Err(Error::invalid("invalid_minutes", text));
        }
        Ok(Some(minutes))
    }

    /// Never less than what was asked for. Then it is refused instead.
    pub(crate) fn check(&self, title: &str, limits: &Limits) -> Result<()> {
        let refused = |why: &str| Err(Error::conflict("limits_unavailable", format!("{title} {why}")));
        let hosts = match &limits.network {
            Network::Hosts(hosts) => hosts.as_slice(),
            _ => &[],
        };
        if !self.can(Ability::ChosenHosts) && limits.network != Network::Everything {
            return refused(
                "can't close the network, so agents there could reach everything. Choose a profile that allows \
                 that, or another kind of sandbox.",
            );
        }
        if let Some(host) = hosts.iter().find(|host| !self.can(Ability::ChosenPorts) && host.port().is_some())
        {
            return refused(&format!(
                "can't open a single port, as this profile wants for {host}. Choose another profile."
            ));
        }
        if self.is_away() && hosts.iter().any(huxflux_protocol::Host::is_local) {
            return refused(
                "isn't in your network, so it can't reach the places there that this profile lists.",
            );
        }
        if !self.can(Ability::HiddenCredentials) && !limits.credentials.is_empty() {
            return refused(
                "can't keep credentials away from agents. Choose a profile without any, or another kind.",
            );
        }
        Ok(())
    }

    pub(crate) fn missing(&self) -> Vec<String> {
        let all = [
            (Ability::ChosenHosts, "It can't limit the network, so agents in it reach the whole internet."),
            (Ability::ChosenPorts, "It can't open single ports, only whole places on the network."),
            (Ability::HiddenCredentials, "It can't hide credentials, so profiles with some are refused."),
            (Ability::SharedLogins, "Sign in to each coding agent again in every new sandbox."),
            (
                Ability::KeptFiles,
                "Its files are gone when it stops. Unfinished work is saved before, to a branch or to this computer.",
            ),
        ];
        all.into_iter().filter(|(ability, _)| !self.can(*ability)).map(|(_, text)| text.to_owned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(minutes: Option<u32>) -> Sandbox {
        Sandbox {
            id: SandboxId::generate(),
            machine: MachineId::generate(),
            name: "a".into(),
            kind: "b".into(),
            image: "c".into(),
            profile: None,
            is_wanted: true,
            is_running: true,
            problem: None,
            minutes,
            since_ms: None,
            ends_at_ms: None,
            stage: Stage::Usual,
            is_saved: false,
            at_risk: None,
        }
    }

    #[test]
    fn it_says_when_it_is_about_to_end_and_then_ends() {
        let one = sandbox(Some(30)).with_end(5);
        let end = 30 * MINUTE + 5;
        assert_eq!(one.ends_at_ms, Some(end));
        assert_eq!(one.clone().with_end(500).ends_at_ms, Some(end), "a second try doesn't move it");
        for (now, wanted, stage) in [
            (end - WARNING - 1, true, Stage::Usual),
            (end - WARNING, true, Stage::Ending),
            (end - 1, true, Stage::Ending),
            (end, false, Stage::Over),
        ] {
            let then = one.clone().at(now);
            assert_eq!((then.is_wanted, then.stage), (wanted, stage), "{now}");
        }
        let endless = sandbox(None).with_end(5);
        assert_eq!(endless.clone().at(i64::MAX), endless);
        let leaving = Sandbox { stage: Stage::Leaving, ..one.clone() };
        assert_eq!(leaving.clone().at(end - 1), leaving, "a delete goes on");
        assert_eq!(leaving.at(end).stage, Stage::Leaving);
        let stopped = Sandbox { is_wanted: false, ..one };
        assert_eq!(stopped.clone().at(end), stopped, "the user was first");
    }

    fn cloud(missing: Ability) -> Abilities {
        let can = Ability::ALL.into_iter().filter(|ability| *ability != missing).collect();
        Abilities { isolation: Isolation::CloudSandbox, longest_minutes: Some(100), can }
    }

    #[test]
    fn whatever_costs_money_has_an_end() {
        assert_eq!(Abilities::local().minutes(None).unwrap(), None);
        assert_eq!(Abilities::local().minutes(Some(5)).unwrap(), Some(5));
        let cloud = cloud(Ability::SharedLogins);
        assert_eq!(cloud.minutes(None).unwrap(), Some(100));
        for wrong in [0, 101] {
            assert_eq!(cloud.minutes(Some(wrong)).unwrap_err().code(), "invalid_minutes");
        }
        let endless = Abilities { longest_minutes: None, ..cloud };
        assert_eq!(endless.minutes(None).unwrap(), Some(USUAL_MINUTES));
    }

    #[test]
    fn what_a_kind_can_not_hold_is_refused() {
        let hosts = |hosts: &[&str]| Network::Hosts(hosts.iter().map(|host| host.parse().unwrap()).collect());
        let with = |network| Limits { network, ..Limits::default() };
        let [all, no_hosts, no_ports] =
            [Ability::SharedLogins, Ability::ChosenHosts, Ability::ChosenPorts].map(cloud);
        let local = Abilities::local();
        for (abilities, network, fits) in [
            (&all, Network::Nothing, true),
            (&all, hosts(&["a.dev:22"]), true),
            (&all, hosts(&["nas.local"]), false),
            (&local, hosts(&["nas.local"]), true),
            (&no_ports, hosts(&["a.dev:22"]), false),
            (&no_ports, hosts(&["a.dev"]), true),
            (&no_hosts, hosts(&["a.dev"]), false),
            (&no_hosts, Network::Nothing, false),
            (&no_hosts, Network::Everything, true),
        ] {
            assert_eq!(abilities.check("It", &with(network.clone())).is_ok(), fits, "{network:?}");
        }
        assert_eq!(local.missing(), Vec::<String>::new());
        assert_eq!(all.missing().len(), 1);
    }

    #[test]
    fn an_image_can_not_be_an_option() {
        let new = |image: &str| {
            NewSandbox {
                name: "a".into(),
                kind: "b".into(),
                image: image.into(),
                profile: None,
                minutes: None,
            }
            .checked()
        };
        assert_eq!(new(" ghcr.io/me/image:1@sha256:ab ").unwrap().image, "ghcr.io/me/image:1@sha256:ab");
        for image in ["", "--privileged", "-v", "a b", "a;b"] {
            assert_eq!(new(image).map_err(|error| error.code()).err(), Some("invalid_image"), "{image}");
        }
    }
}
