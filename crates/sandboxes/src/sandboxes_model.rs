use std::collections::BTreeMap;

use huxflux_kernel::{Error, MachineId, ProfileId, Result, SandboxId, check_name};
use huxflux_protocol::Limits;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::sandboxes_kind::Found;

const LONGEST_IMAGE: usize = 500;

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
    /// Why it doesn't run although it should.
    pub problem: Option<String>,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SandboxKind)]
pub struct KindInfo {
    pub name: String,
    pub title: String,
    /// Why it doesn't work here, and what to do.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Sandboxes)]
pub struct Overview {
    pub kinds: Vec<KindInfo>,
    pub sandboxes: Vec<Sandbox>,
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

/// What has to happen with one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// `is_new` if its runner needs a new token.
    Start {
        is_new: bool,
    },
    Stop,
    /// Nobody knows it any more.
    Remove,
}

/// Compares what should be with what is. `wanted` has the limits of those that should run, and `applied` those that this
/// hub gave out since it started.
pub(crate) fn steps(
    wanted: &BTreeMap<SandboxId, Option<Limits>>,
    found: &[Found],
    applied: &BTreeMap<SandboxId, Limits>,
) -> Vec<(SandboxId, Step)> {
    let is_running = |id| found.iter().any(|one| one.id == id && one.is_running);
    let of_wanted = wanted.iter().filter_map(|(id, limits)| match limits {
        Some(_) if !is_running(*id) => Some((*id, Step::Start { is_new: true })),
        Some(limits) if applied.get(id) != Some(limits) => Some((*id, Step::Start { is_new: false })),
        None if is_running(*id) => Some((*id, Step::Stop)),
        _ => None,
    });
    let forgotten =
        found.iter().filter(|one| !wanted.contains_key(&one.id)).map(|one| (one.id, Step::Remove));
    of_wanted.chain(forgotten).collect()
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::Network;

    use super::*;

    #[test]
    fn what_is_becomes_what_should_be() {
        let id = SandboxId::generate();
        let (some, other) = (Limits::default(), Limits { network: Network::Everything, ..Limits::default() });
        let running = |is_running| vec![Found { id, is_running }];
        for (wanted, found, applied, expected) in [
            (Some(Some(&some)), vec![], None, Some(Step::Start { is_new: true })),
            (Some(Some(&some)), running(false), Some(&some), Some(Step::Start { is_new: true })),
            (Some(Some(&some)), running(true), Some(&some), None),
            // After a restart of the hub, and after a change of the profile.
            (Some(Some(&some)), running(true), None, Some(Step::Start { is_new: false })),
            (Some(Some(&some)), running(true), Some(&other), Some(Step::Start { is_new: false })),
            (Some(None), running(true), Some(&some), Some(Step::Stop)),
            (Some(None), running(false), None, None),
            (None, running(false), None, Some(Step::Remove)),
        ] {
            let wanted = wanted.map(|limits| (id, limits.cloned())).into_iter().collect();
            let applied = applied.map(|limits| (id, limits.clone())).into_iter().collect();
            let steps = steps(&wanted, &found, &applied);
            assert_eq!(steps, expected.map(|step| (id, step)).into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn an_image_can_not_be_an_option() {
        let new = |image: &str| {
            NewSandbox { name: "a".into(), kind: "b".into(), image: image.into(), profile: None }.checked()
        };
        assert_eq!(new(" ghcr.io/me/image:1@sha256:ab ").unwrap().image, "ghcr.io/me/image:1@sha256:ab");
        for image in ["", "--privileged", "-v", "a b", "a;b"] {
            assert_eq!(new(image).map_err(|error| error.code()).err(), Some("invalid_image"), "{image}");
        }
    }
}
