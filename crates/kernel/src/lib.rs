//! IDs, errors, lifecycles, secrets, links, and the form of agents' settings and commands. Depends on no other Huxflux crate.

mod account;
mod address;
mod budget;
mod clock;
mod command;
mod error;
mod file_hash;
mod ids;
mod link;
mod name;
mod retry;
mod secret;
mod service;
mod setting;

pub use account::Account;
pub use address::{is_link_local, is_protected, is_public, is_this_computer, public_site};
pub use budget::{Limit, Used, wait_after};
pub use clock::{Clock, in_ms};
pub use command::{command_word, runs_command, why_left_out};
pub use error::{Error, ErrorKind, Result};
pub use file_hash::{FileHash, FileHasher, ParseHashError};
pub use ids::{
    AccountId, AgentId, ArtifactId, ArtifactKeyId, ChangeId, ClientId, CommandId, CommentId,
    ConnectRequestId, ConnectionId, CrashId, CredentialId, DeviceId, DocumentId, EntryId, FetchId, GrantId,
    ImportId, LocalhostId, MachineId, MergeId, NotificationId, OutsideRequestId, ParseIdError, PreviewId,
    ProfileId, ProjectId, PullId, RecordId, RepositoryId, RequestId, SandboxId, ServerId, SpoolId, TaskId,
    TerminalId, TurnId, VersionId, WorkspaceId,
};
pub use link::{Link, LinkKind, address_in, is_ticket_key, ticket_id};
pub use name::{check_name, harmless_name};
pub use retry::Retry;
pub use secret::{ApiKey, Token, hash_secret, random};
pub use service::{Service, Supervisor};
pub use setting::{check_setting, find_setting, setting_values};
