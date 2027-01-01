//! What an agent's programs can reach on a machine.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{Host, ReadableSecret, UsedCredential};

/// What agents on this machine can be given. Sent after every connect.
pub const MACHINE_ACCESS: &str = "runner.access";

/// Where an agent works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunsIn {
    /// A computer of the user, such as a laptop or a server.
    #[default]
    Machine,
    /// A container or a small virtual machine on the hub's computer.
    LocalSandbox,
    /// A machine at a cloud service.
    CloudSandbox,
}

/// How much an agent can access in the place where it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    /// Its workspace, and what its profile allows.
    #[default]
    Limited,
    /// Everything in there. On a machine, that is what the user's account can. In a sandbox, it is the sandbox and the
    /// internet, and nothing of the user's computer.
    Full,
}

/// The default allows nothing, so a mistake can't open anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub runs_in: RunsIn,
    pub level: AccessLevel,
    /// Folders and files besides the workspace. `~/` stands for the user's home folder on that machine.
    pub read: Vec<String>,
    pub change: Vec<String>,
    pub network: Network,
    #[serde(default)]
    pub credentials: Vec<UsedCredential>,
    /// Secrets that its programs read from a variable, so it can read them too. They have nothing to do with its limits.
    #[serde(default)]
    pub readable: Vec<ReadableSecret>,
    #[serde(default)]
    pub browser: Browser,
}

/// Which browser an agent has for web pages. A later one can do more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case", from = "Known")]
pub enum Browser {
    #[default]
    None,
    /// One of its own on its machine, to test what it builds. It has the network of the agent, and no logins.
    Own,
    /// A tab of its own in the user's Chrome on the same computer, where it acts as the user. The user allows each site.
    Chrome,
}

/// What was saved before an update only says whether there is one.
#[derive(Deserialize)]
#[serde(untagged, expecting = "expected none, own or chrome")]
enum Known {
    Whether(bool),
    Which(Which),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Which {
    None,
    Own,
    Chrome,
}

impl From<Known> for Browser {
    fn from(known: Known) -> Self {
        match known {
            Known::Whether(false) | Known::Which(Which::None) => Self::None,
            Known::Whether(true) | Known::Which(Which::Own) => Self::Own,
            Known::Which(Which::Chrome) => Self::Chrome,
        }
    }
}

impl Limits {
    pub fn full(runs_in: RunsIn) -> Self {
        Self { runs_in, level: AccessLevel::Full, network: Network::Everything, ..Self::default() }
    }

    /// Whether nothing stands between it and the user's account. In a sandbox, something always does.
    pub fn is_unlimited(&self) -> bool {
        self.runs_in == RunsIn::Machine && self.level == AccessLevel::Full
    }
}

/// The harness's own service can always be reached, or it could not work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    #[default]
    Nothing,
    Hosts(Vec<Host>),
    /// The internet. Places in the user's own network are still closed.
    Everything,
}

/// Content of `runner.access`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct KnownAccess {
    pub ways: Vec<AccessWay>,
}

/// One choice that a machine knows. What isn't listed doesn't exist there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AccessWay {
    pub runs_in: RunsIn,
    pub level: AccessLevel,
    /// Why it doesn't work there, and what to do about that. Missing if it works.
    pub problem: Option<String>,
    /// What stays open although the limits work. Missing if nothing does.
    #[serde(default)]
    pub warning: Option<String>,
    /// What is weaker about a browser of its own there. Show it once, when the user turns that on.
    #[serde(default)]
    pub browser_warning: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_saved_before_an_update_keeps_its_browser() {
        for (known, browser) in [
            ("true", Browser::Own),
            ("false", Browser::None),
            ("\"none\"", Browser::None),
            ("\"own\"", Browser::Own),
            ("\"chrome\"", Browser::Chrome),
        ] {
            assert_eq!(serde_json::from_str::<Browser>(known).unwrap(), browser);
        }
        assert!(
            serde_json::from_str::<Browser>("\"safari\"").unwrap_err().to_string().contains("own or chrome")
        );
        assert_eq!(serde_json::to_string(&Browser::Chrome).unwrap(), "\"chrome\"");
    }
}
