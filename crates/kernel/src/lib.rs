//! IDs, errors, lifecycles, secrets, and the form of agents' settings. Depends on no other Huxflux crate.

mod error;
mod file_hash;
mod ids;
mod name;
mod secret;
mod service;
mod setting;

pub use error::{Error, ErrorKind, Result};
pub use file_hash::{FileHash, FileHasher, ParseHashError};
pub use ids::{
    AgentId, ChangeId, ClientId, CommandId, CommentId, DeviceId, EntryId, FetchId, GrantId, MachineId,
    MergeId, NotificationId, ParseIdError, ProjectId, PullId, RepositoryId, RequestId, SpoolId, TaskId,
    TurnId, WorkspaceId,
};
pub use name::check_name;
pub use secret::{Token, hash_secret, random};
pub use service::{Service, Supervisor};
pub use setting::{check_setting, find_setting};
