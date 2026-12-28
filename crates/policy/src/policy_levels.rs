//! How freely each action may be done, and which setting applies. Pure.

use huxflux_kernel::{AgentId, ProjectId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// An enum with one fixed text per value, used in the API and the database.
macro_rules! text_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$value_doc:meta])* $value:ident = $text:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
        pub enum $name { $($(#[$value_doc])* #[serde(rename = $text)] $value,)* }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$value),*];

            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$value => $text),* }
            }
        }
    };
}

pub(crate) use text_enum;

text_enum! {
    /// Something an agent may need permission for.
    Action {
        StartWorker = "start_worker",
        StartProject = "start_project",
        MergeIntegration = "merge_integration",
        MergeMain = "merge_main",
        OpenPullRequest = "open_pull_request",
        CreateSandbox = "create_sandbox",
        PushArtifact = "push_artifact",
        ExceedBudget = "exceed_budget",
    }
}

text_enum! {
    /// How freely an agent may do something. Ordered from strict to free.
    Level {
        /// Not possible, whatever anyone says in chat.
        Never = "never",
        /// The user approves each time.
        Ask = "ask",
        /// Allowed once the user has said so in the conversation.
        IfTold = "if_told",
        Always = "always",
    }
}

text_enum! {
    Preset {
        Supervised = "supervised",
        Collaborative = "collaborative",
        Autonomous = "autonomous",
    }
}

impl Preset {
    pub const fn level(self, action: Action) -> Level {
        use Level::{Always, Ask, IfTold};
        let (supervised, collaborative, autonomous) = match action {
            Action::StartWorker | Action::MergeIntegration => (Ask, Always, Always),
            Action::MergeMain | Action::OpenPullRequest | Action::CreateSandbox => (Ask, IfTold, Always),
            Action::StartProject => (Ask, Ask, Always),
            Action::PushArtifact => (Ask, Ask, IfTold),
            Action::ExceedBudget => (Ask, Ask, Ask),
        };
        match self {
            Self::Supervised => supervised,
            Self::Collaborative => collaborative,
            Self::Autonomous => autonomous,
        }
    }
}

/// Where a level is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Default,
    /// Replaces the default for everyone in the project.
    Project(ProjectId),
    /// Can only make an agent's permissions stricter.
    Agent(AgentId),
}

/// The level that applies, from those set in each scope.
pub(crate) fn effective(
    action: Action,
    default: Option<Level>,
    project: Option<Level>,
    agent: Option<Level>,
) -> Level {
    let shared = project.or(default).unwrap_or(Preset::Collaborative.level(action));
    agent.map_or(shared, |own| own.min(shared))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_come_from_the_closest_scope_and_agents_only_get_stricter() {
        let level = |default, project, agent| effective(Action::MergeMain, default, project, agent);
        assert_eq!(level(None, None, None), Level::IfTold, "collaborative is the default");
        assert_eq!(level(Some(Level::Never), None, None), Level::Never);
        assert_eq!(level(Some(Level::Never), Some(Level::Always), None), Level::Always);
        assert_eq!(level(None, None, Some(Level::Ask)), Level::Ask);
        assert_eq!(level(Some(Level::Ask), None, Some(Level::Always)), Level::Ask);
    }
}
