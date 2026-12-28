//! IDs, errors and lifecycles. Depends on no other Huxflux crate.

mod error;
mod ids;
mod service;

pub use error::{Error, ErrorKind, Result};
pub use ids::{
    AgentId, CommandId, EntryId, GrantId, MachineId, ParseIdError, ProjectId, RepositoryId, RequestId,
    SpoolId, TokenId, TurnId, WorkspaceId,
};
pub use service::{Service, Supervisor};
