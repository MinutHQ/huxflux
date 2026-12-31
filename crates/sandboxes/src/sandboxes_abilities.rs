//! What a kind of sandbox can hold, and what the user hears about the rest.

use huxflux_kernel::{Error, Result};
use huxflux_protocol::{Ability, Limits, Network, UsedCredential};

use crate::sandboxes_kind::Abilities;

/// For a sandbox that costs money, if the user chooses nothing else.
const USUAL_MINUTES: u32 = 4 * 60;

/// A runner keeps the program of an idle agent for ten minutes, and counts as busy until then.
const SHORTEST_PAUSE: u32 = 10;
const LONGEST_PAUSE: u32 = 24 * 60;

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

    /// Only one that costs money while it runs. One that doesn't keep its files has its work saved on the hub first.
    pub(crate) fn can_pause(&self) -> bool {
        self.is_away()
    }

    /// After how long one is paused.
    pub(crate) fn pause(&self, wanted: Option<u32>) -> Result<Option<u32>> {
        let Some(minutes) = wanted.filter(|_| self.can_pause()) else { return Ok(None) };
        if (SHORTEST_PAUSE..=LONGEST_PAUSE).contains(&minutes) {
            return Ok(Some(minutes));
        }
        let text = format!("Choose between {SHORTEST_PAUSE} and {LONGEST_PAUSE} minutes, or turn it off.");
        Err(Error::invalid("invalid_minutes", text))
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

    /// The same for a credential that the user gives those who work there.
    pub(crate) fn check_given(&self, title: &str, used: &UsedCredential) -> Result<()> {
        let is_chosen = self.can(Ability::ChosenHosts);
        let network = if is_chosen { Network::Hosts(used.hosts.clone()) } else { Network::Everything };
        let credentials = vec![used.clone()];
        self.check(title, &Limits { isolation: self.isolation, network, credentials, ..Limits::default() })
    }

    pub(crate) fn missing(&self) -> Vec<String> {
        let all = [
            (Ability::ChosenHosts, "It can't limit the network, so agents in it reach the whole internet."),
            (Ability::ChosenPorts, "It can't open single ports, only whole places on the network."),
            (Ability::HiddenCredentials, "It can't hide credentials, so profiles with some are refused."),
            (Ability::SharedLogins, "Sign in to each coding agent again in every new sandbox."),
            (
                Ability::KeptFiles,
                "Its files are gone when it stops or pauses. Unfinished work is saved to this hub before and comes back, but \
                 not ignored files, such as installed packages.",
            ),
        ];
        all.into_iter().filter(|(ability, _)| !self.can(*ability)).map(|(_, text)| text.to_owned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::Isolation;

    use super::*;

    #[test]
    fn only_what_costs_money_is_paused() {
        let all = cloud(Ability::SharedLogins);
        assert_eq!(all.pause(Some(10)).unwrap(), Some(10));
        assert_eq!(all.pause(None).unwrap(), None);
        for wrong in [0, 9, 1441] {
            assert_eq!(all.pause(Some(wrong)).unwrap_err().code(), "invalid_minutes");
        }
        assert_eq!(cloud(Ability::KeptFiles).pause(Some(10)).unwrap(), Some(10));
        assert_eq!(Abilities::local().pause(Some(10)).unwrap(), None);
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
}
