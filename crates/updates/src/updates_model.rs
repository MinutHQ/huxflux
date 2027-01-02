use huxflux_kernel::MachineId;
use huxflux_protocol::{SignedRelease, UpdateStep};
use huxflux_releases::{Channel, Note, Version};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What happens by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Automatic {
    /// New versions are installed once no agent works, and after a day in any case. That doesn't stop agents.
    Install,
    /// The hub only looks for new versions, and the user installs them.
    Look,
    /// Nothing, until a client asks.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// The hub is away for a few seconds, and agents go on. Each machine follows once no agent works there. That ends
    /// programs that agents with limits left running there.
    Now,
    /// The hub waits too, until no agent works anywhere.
    Idle,
}

/// Everything about versions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct UpdateState {
    /// What the hub runs now.
    pub version: String,
    /// Why this hub can't update itself, for the user. Then it still says what is available, if it can find out.
    pub cannot: Option<String>,
    /// Why this hub can't look for new versions, for the user. Missing if it can.
    pub cannot_look: Option<String>,
    pub channel: Channel,
    pub automatic: Automatic,
    /// Unix time in milliseconds. Missing until it looked for the first time.
    pub checked_at_ms: Option<i64>,
    /// Missing if this is the newest.
    pub available: Option<Available>,
    /// What the user asked for, until the hub and the connected machines have it.
    pub wanted: Option<When>,
    /// How far the hub itself is. Missing if nothing is going on.
    pub step: Option<UpdateStep>,
    /// Why looking or downloading failed the last time, for the user.
    pub problem: Option<String>,
    pub last: Option<LastUpdate>,
    /// Those that were connected at least once.
    pub machines: Vec<MachineVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Available {
    pub version: String,
    /// Unix time in milliseconds.
    pub released_at_ms: i64,
    pub notes: Vec<Note>,
    /// Of the download for this computer, in bytes. Missing if there is none for it.
    pub size: Option<u64>,
}

/// How the last change of the hub's version went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct LastUpdate {
    pub from: String,
    pub to: String,
    /// Unix time in milliseconds.
    pub at_ms: i64,
    /// Why the hub went back to `from`, for the user. Everything is as it was before. Missing if it went well.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct MachineVersion {
    pub machine: MachineId,
    pub version: String,
    /// Missing if nothing is going on there.
    pub step: Option<UpdateStep>,
    /// Why it stays as it is, for the user.
    pub problem: Option<String>,
}

/// What you leave out stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChangeUpdates {
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub automatic: Option<Automatic>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub struct InstallUpdate {
    /// The one that you showed the user. If there is another one by now, this fails.
    pub version: String,
    pub when: When,
}

/// What the user has chosen. What is missing is as usual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Choices {
    pub(crate) channel: Option<Channel>,
    pub(crate) automatic: Option<Automatic>,
}

impl Choices {
    /// Whoever installed a beta version gets the next one too.
    pub(crate) fn channel(self, running: &Version) -> Channel {
        self.channel.unwrap_or_else(|| Channel::of(running))
    }

    pub(crate) fn automatic(self, running: &Version) -> Automatic {
        self.automatic.unwrap_or(match self.channel(running) {
            Channel::Stable => Automatic::Install,
            Channel::Beta => Automatic::Look,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Wanted {
    pub(crate) version: Version,
    pub(crate) when: When,
    pub(crate) at_ms: i64,
}

/// What looking gave the last time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Found {
    pub(crate) channel: Channel,
    pub(crate) at_ms: i64,
    /// Missing if nothing was ever released there.
    pub(crate) release: Option<FoundRelease>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FoundRelease {
    pub(crate) version: Version,
    pub(crate) released_at_ms: i64,
    pub(crate) signed: SignedRelease,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_stable_versions_are_installed_without_being_asked_for() {
        let (stable, beta) = (Some(Channel::Stable), Some(Channel::Beta));
        for (running, channel, automatic, expected) in [
            ("1.0.0", None, None, Automatic::Install),
            ("1.0.0-beta.1", None, None, Automatic::Look),
            ("1.0.0-beta.1", stable, None, Automatic::Install),
            ("1.0.0", beta, None, Automatic::Look),
            ("1.0.0", beta, Some(Automatic::Install), Automatic::Install),
            ("1.0.0", stable, Some(Automatic::Nothing), Automatic::Nothing),
        ] {
            let choices = Choices { channel, automatic };
            let found = choices.automatic(&running.parse().unwrap());
            assert_eq!(found, expected, "{running} {channel:?} {automatic:?}");
        }
    }
}
