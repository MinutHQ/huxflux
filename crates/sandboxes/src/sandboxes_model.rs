use huxflux_kernel::{Error, MachineId, ProfileId, Result, SandboxId, check_name};
use huxflux_protocol::{AccessLevel, RunsIn};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::sandboxes_saving::{Saving, SavingChoice};

const LONGEST_IMAGE: usize = 500;
pub(crate) const MINUTE: i64 = 60_000;
/// How long before its end the user hears about it.
const WARNING: i64 = 10 * MINUTE;
const USUAL_PAUSE: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Sandbox {
    pub id: SandboxId,
    /// Where its agents run.
    pub machine: MachineId,
    pub name: String,
    pub kind: String,
    pub image: String,
    /// On this computer, or at a cloud service.
    pub runs_in: RunsIn,
    /// What all who work in it can access at most. Full is the whole internet, and nothing in the user's own network.
    pub level: AccessLevel,
    /// What limited allows. Without one, the built-in profile.
    pub profile: Option<ProfileId>,
    /// Whether the user wants it to run.
    pub is_wanted: bool,
    pub is_running: bool,
    /// What is wrong with it, such as why it doesn't run although it should.
    pub problem: Option<String>,
    /// The most minutes that it runs after each start by the user. Missing if there is no end.
    pub minutes: Option<u32>,
    /// After how many minutes without any work it is paused. Missing if never.
    pub pause_minutes: Option<u32>,
    /// What was left of its time when it was paused, in milliseconds.
    pub left_ms: Option<i64>,
    /// Since when it runs, in Unix milliseconds.
    pub since_ms: Option<i64>,
    /// When it is stopped. Starting it again before that moves this on.
    pub ends_at_ms: Option<i64>,
    pub stage: Stage,
    /// Nothing was in it that would be lost, when it was last stopped.
    pub is_saved: bool,
    /// Work in it would be lost now, and why it can't be saved. The user should do something.
    pub at_risk: Option<String>,
    /// What happens to unfinished work in it. What is missing is as for all sandboxes.
    pub saving: SavingChoice,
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
    /// Stopped with its files, because nothing happened in it. Any work for it starts it again.
    Paused,
    /// It was paused and starts again. Work for it waits until then.
    Waking,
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
    /// What all who work in it can access at most. Full is the whole internet, and nothing in the user's own network.
    #[serde(default)]
    pub level: AccessLevel,
    /// What limited allows. Without one, the built-in profile.
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// The most minutes that it runs. One that costs money always has an end, by default after four hours.
    #[serde(default)]
    pub minutes: Option<u32>,
    /// After how many minutes without any work it is paused, or `null` for never. Only for a kind that can do it.
    #[serde(default = "usual_pause")]
    pub pause_minutes: Option<u32>,
}

#[allow(clippy::unnecessary_wraps, reason = "serde wants the type of the field")]
fn usual_pause() -> Option<u32> {
    Some(USUAL_PAUSE)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SandboxKind)]
pub struct KindInfo {
    pub name: String,
    pub title: String,
    /// Why it doesn't work here, and what to do.
    pub problem: Option<String>,
    /// On this computer, or at a cloud service, where it costs money while it runs.
    pub runs_in: RunsIn,
    /// What it can't do, for people. Show it before one is made.
    pub cannot: Vec<String>,
    pub longest_minutes: Option<u32>,
    /// Whether one can be paused while nothing happens in it.
    pub can_pause: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Sandboxes)]
pub struct Overview {
    pub kinds: Vec<KindInfo>,
    pub sandboxes: Vec<Sandbox>,
    /// Those that this hub finds but doesn't know. They can hold work and cost money.
    pub unknown: Vec<Unknown>,
    /// What happens to unfinished work, for all that have no choice of their own.
    pub saving: Saving,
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
        let time = self.left_ms.or(self.minutes.map(|minutes| i64::from(minutes) * MINUTE));
        Self { ends_at_ms: self.ends_at_ms.or(time.map(|time| now + time)), left_ms: None, ..self }
    }

    pub(crate) fn can_rest(&self) -> bool {
        self.is_wanted && matches!(self.stage, Stage::Usual | Stage::Ending)
    }

    /// The time in which it is paused doesn't count.
    pub(crate) fn paused(self, now: i64) -> Self {
        let left_ms = self.ends_at_ms.map(|end| (end - now).max(0));
        Self { is_wanted: false, stage: Stage::Paused, ends_at_ms: None, left_ms, ..self }
    }

    pub(crate) fn waking(self) -> Self {
        Self { is_wanted: true, stage: Stage::Waking, problem: None, ..self }
    }

    /// The user is there, so it gets its full time again.
    pub(crate) fn with_full_time(self) -> Self {
        Self { ends_at_ms: None, left_ms: None, ..self }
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
            runs_in: RunsIn::LocalSandbox,
            level: AccessLevel::Limited,
            profile: None,
            is_wanted: true,
            is_running: true,
            problem: None,
            minutes,
            pause_minutes: Some(10),
            left_ms: None,
            since_ms: None,
            ends_at_ms: None,
            stage: Stage::Usual,
            is_saved: false,
            at_risk: None,
            saving: SavingChoice::default(),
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

    #[test]
    fn a_pause_costs_none_of_its_time() {
        let one = sandbox(Some(30)).with_end(0).at(25 * MINUTE);
        assert!(one.stage == Stage::Ending && one.can_rest());
        let paused = one.paused(25 * MINUTE);
        assert_eq!((paused.is_wanted, paused.ends_at_ms, paused.left_ms), (false, None, Some(5 * MINUTE)));
        assert_eq!(paused.clone().at(i64::MAX), paused, "its time can't be over");
        let again = paused.clone().waking().with_end(100 * MINUTE);
        assert_eq!((again.stage, again.ends_at_ms), (Stage::Waking, Some(105 * MINUTE)));
        assert!(!again.can_rest());
        assert_eq!(again.at(105 * MINUTE).stage, Stage::Over, "also if it never came");
        let with_user = paused.waking().with_full_time().with_end(100 * MINUTE);
        assert_eq!(with_user.ends_at_ms, Some(130 * MINUTE));
    }

    #[test]
    fn an_image_can_not_be_an_option() {
        let new = |image: &str| {
            NewSandbox {
                name: "a".into(),
                kind: "b".into(),
                image: image.into(),
                level: AccessLevel::Limited,
                profile: None,
                minutes: None,
                pause_minutes: None,
            }
            .checked()
        };
        assert_eq!(new(" ghcr.io/me/image:1@sha256:ab ").unwrap().image, "ghcr.io/me/image:1@sha256:ab");
        for image in ["", "--privileged", "-v", "a b", "a;b"] {
            assert_eq!(new(image).map_err(|error| error.code()).err(), Some("invalid_image"), "{image}");
        }
    }
}
