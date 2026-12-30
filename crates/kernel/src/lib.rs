//! IDs, errors, lifecycles, and the form of agents' settings. Depends on no other Huxflux crate.

mod error;
mod ids;
mod name;
mod service;
mod setting;

pub use error::{Error, ErrorKind, Result};
pub use ids::{
    AgentId, ClientId, CommandId, EntryId, GrantId, MachineId, ParseIdError, ProjectId, RepositoryId,
    RequestId, SpoolId, TurnId, WorkspaceId,
};
pub use name::check_name;
pub use service::{Service, Supervisor};
pub use setting::{check_setting, find_setting};
