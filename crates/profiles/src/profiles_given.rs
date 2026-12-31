use std::{
    fmt::{self, Display, Formatter},
    str::FromStr,
};

use huxflux_kernel::{AgentId, MachineId, ParseIdError, ProjectId};

/// Who can use a credential besides those whose profile has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GivenTo {
    Everyone,
    Project(ProjectId),
    Agent(AgentId),
    /// All who work in this sandbox.
    Machine(MachineId),
}

impl Display for GivenTo {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Everyone => f.write_str("default"),
            Self::Project(id) => id.fmt(f),
            Self::Agent(id) => id.fmt(f),
            Self::Machine(id) => id.fmt(f),
        }
    }
}

impl FromStr for GivenTo {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, ParseIdError> {
        if text == "default" {
            return Ok(Self::Everyone);
        }
        let project = text.parse().map(Self::Project);
        let agent = |_| text.parse().map(Self::Agent);
        project.or_else(agent).or_else(|_| text.parse().map(Self::Machine))
    }
}
