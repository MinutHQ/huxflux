//! IDs, errors and lifecycles. Depends on no other Huxflux crate.

mod error;
mod ids;
mod name;
mod service;

pub use error::{Error, ErrorKind, Result};
pub use ids::{
    AgentId, ClientId, CommandId, EntryId, GrantId, MachineId, ParseIdError, ProjectId, RepositoryId,
    RequestId, SpoolId, TurnId, WorkspaceId,
};
pub use name::check_name;
pub use service::{Service, Supervisor};
