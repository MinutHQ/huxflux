use std::{borrow::Cow, fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use utoipa::openapi::{ObjectBuilder, RefOr, Schema, Type};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
pub struct ParseIdError {
    expected: &'static str,
}

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected an ID that starts with \"{}_\"", self.expected)
    }
}

impl std::error::Error for ParseIdError {}

/// Declares an ID that sorts by creation time and shows its type: `agt_0199…`.
macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident = $prefix:literal;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($prefix, "_{}"), self.0.as_simple())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self, f)
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.strip_prefix(concat!($prefix, "_"))
                    .and_then(|rest| Uuid::try_parse(rest).ok())
                    .map(Self)
                    .ok_or(ParseIdError { expected: $prefix })
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Cow::<'de, str>::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
            }
        }

        impl utoipa::PartialSchema for $name {
            fn schema() -> RefOr<Schema> {
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .pattern(Some(concat!("^", $prefix, "_[0-9a-f]{32}$")))
                    .into()
            }
        }

        impl utoipa::ToSchema for $name {}
    )*};
}

ids! {
    AgentId = "agt";
    TurnId = "trn";
    /// One item in an agent's transcript.
    EntryId = "ent";
    RequestId = "req";
    /// A file that the user wants from an agent's machine.
    FetchId = "fch";
    /// A conversation as it was before the user went to another moment of it.
    VersionId = "ver";
    ProjectId = "prj";
    /// Extra permission the user gave an agent in conversation.
    GrantId = "grt";
    /// A named set of limits for agents.
    ProfileId = "prf";
    /// A server in a workspace that the user looks at in a browser.
    PreviewId = "prv";
    /// The ports of a workspace while a device of the user has them too.
    LocalhostId = "lcl";
    /// The user's access to a service, which agents use without seeing it.
    CredentialId = "crd";
    MachineId = "mch";
    /// Another login of a harness on a machine.
    AccountId = "acc";
    /// Chats that the user imported together.
    ImportId = "imp";
    /// A machine that the hub made.
    SandboxId = "sbx";
    RepositoryId = "rep";
    WorkspaceId = "wsp";
    TaskId = "tsk";
    /// Something that an agent made for people to look at.
    ArtifactId = "art";
    /// What people edit together, from when it was opened until it is forgotten.
    DocumentId = "doc";
    /// Something that a person entered in a page.
    RecordId = "rec";
    /// A remark on a task or an artifact.
    CommentId = "cmt";
    /// A change to a task, which can be undone.
    ChangeId = "chg";
    MergeId = "mrg";
    /// What is known about a part of Huxflux that ended unexpectedly.
    CrashId = "crs";
    TerminalId = "trm";
    /// An instruction from the hub to a runner.
    CommandId = "cmd";
    /// Identifies a runner's on-disk event buffer, so the hub notices if it was lost.
    SpoolId = "spl";
    /// A pull request, which some code hosts call a merge request.
    PullId = "pul";
    /// An app or script that uses the hub's API.
    ClientId = "cln";
    /// An agent system outside Huxflux that gives work to the hub's agents.
    ConnectionId = "con";
    /// Another system that asks the user whether it may connect.
    ConnectRequestId = "cnr";
    /// Work that an outside agent asked for.
    OutsideRequestId = "orq";
    /// Another system that artifacts are exchanged with.
    ServerId = "srv";
    /// The key of one of those for this hub.
    ArtifactKeyId = "key";
    /// Somewhere that notifications are sent to.
    DeviceId = "dev";
    NotificationId = "ntf";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_rejects_other_types() {
        let id = AgentId::generate();
        assert_eq!(id.to_string().parse(), Ok(id));
        assert!(id.to_string().parse::<TurnId>().is_err());
        assert!("agt_nope".parse::<AgentId>().is_err());
    }
}
