//! How freely each action may be done, and which setting applies. Pure.

use std::{fmt, str::FromStr};

use huxflux_kernel::{AgentId, ParseIdError, ProjectId};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use utoipa::{
    PartialSchema, ToSchema,
    openapi::{ObjectBuilder, RefOr, Schema, Type},
};

/// An enum with one fixed text per value, used in the API and the database.
macro_rules! text_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$value_doc:meta])* $value:ident = $text:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
        pub enum $name { $($(#[$value_doc])* #[serde(rename = $text)] #[schema(rename = $text)] $value,)* }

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
    Action {
        StartWorker = "start_worker",
        StartProject = "start_project",
        MergeIntegration = "merge_integration",
        MergeMain = "merge_main",
        CreateSandbox = "create_sandbox",
        PushArtifact = "push_artifact",
        ExceedBudget = "exceed_budget",
        /// The user chose the plugin and which agents get its tools.
        UsePlugin = "use_plugin",
        /// Act as the user on one site, in their Chrome.
        UseSite = "use_site",
    }
}

text_enum! {
    /// Ordered from strict to free.
    Level {
        Never = "never",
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

impl Action {
    /// The freest level that it can have. Nothing but an answer about exactly one site gives an agent the user's
    /// sign-ins there.
    pub const fn most(self) -> Level {
        match self {
            Self::UseSite => Level::Ask,
            _ => Level::Always,
        }
    }
}

impl Preset {
    pub const fn level(self, action: Action) -> Level {
        use Level::{Always, Ask, IfTold};
        let (supervised, collaborative, autonomous) = match action {
            Action::StartWorker | Action::MergeIntegration | Action::UsePlugin => (Ask, Always, Always),
            Action::MergeMain | Action::CreateSandbox => (Ask, IfTold, Always),
            Action::StartProject => (Ask, Ask, Always),
            Action::PushArtifact => (Ask, Ask, IfTold),
            Action::ExceedBudget | Action::UseSite => (Ask, Ask, Ask),
        };
        match self {
            Self::Supervised => supervised,
            Self::Collaborative => collaborative,
            Self::Autonomous => autonomous,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Default,
    /// Replaces the default for everyone in the project.
    Project(ProjectId),
    /// Can only make an agent's permissions stricter.
    Agent(AgentId),
}

const DEFAULT: &str = "default";

/// `default`, or the ID of a project or an agent.
impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str(DEFAULT),
            Self::Project(project) => project.fmt(f),
            Self::Agent(agent) => agent.fmt(f),
        }
    }
}

impl FromStr for Scope {
    type Err = ParseIdError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == DEFAULT {
            return Ok(Self::Default);
        }
        text.parse().map(Self::Project).or_else(|_| text.parse().map(Self::Agent))
    }
}

impl Serialize for Scope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(|_| serde::de::Error::custom("expected `default`, a project ID or an agent ID"))
    }
}

impl PartialSchema for Scope {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .description(Some("`default`, or the ID of a project or an agent"))
            .pattern(Some("^(default|(prj|agt)_[0-9a-f]{32})$"))
            .into()
    }
}

impl ToSchema for Scope {}

pub(crate) fn effective(
    action: Action,
    default: Option<Level>,
    project: Option<Level>,
    agent: Option<Level>,
) -> Level {
    let shared = project.or(default).unwrap_or(Preset::Collaborative.level(action));
    agent.map_or(shared, |own| own.min(shared)).min(action.most())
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

    #[test]
    fn nothing_opens_the_users_sites_without_asking() {
        for free in [Level::Ask, Level::IfTold, Level::Always] {
            assert_eq!(effective(Action::UseSite, Some(free), Some(free), Some(free)), Level::Ask);
        }
        assert_eq!(effective(Action::UseSite, Some(Level::Never), None, None), Level::Never);
        for preset in Preset::ALL {
            assert_eq!(preset.level(Action::UseSite), Level::Ask);
        }
    }

    #[test]
    fn a_scope_keeps_its_meaning_as_text() {
        for scope in
            [Scope::Default, Scope::Project(ProjectId::generate()), Scope::Agent(AgentId::generate())]
        {
            assert_eq!(scope.to_string().parse(), Ok(scope));
        }
        for text in ["", "Default", "agt_1", "mch_00000000000000000000000000000000"] {
            assert!(text.parse::<Scope>().is_err(), "{text}");
        }
    }
}
