//! The Common Artifacts protocol: what an artifact consists of, what is sent over its API, and the rules that a server
//! or client has to follow. It sends nothing itself.

mod address;
mod api;
mod collection;
mod deleted;
mod manifest;
mod media_type;
mod path;
mod person;
mod problem;
mod push;
mod rights;
#[cfg(test)]
mod shared_examples;

pub use address::{BadAddress, api_address, elsewhere, entered, is_local, is_public};
pub use api::{
    Agent, ArtifactInfo, By, CommentChange, CommentInfo, Description, Limits, Me, Missing, NewArtifact,
    NewComment, NewRecord, NewVersion, Page, Person, Place, Record, RecordChanges, Space, Upload, VERSION,
    VersionInfo, WELL_KNOWN,
};
pub use collection::{Actor, Adds, Changes, Collection, Kept, Sees, is_collection_name};
pub use deleted::{Party, hears_of_deletion};
pub use manifest::{FORMAT, Maker, Manifest, PackedFile, Problem, Sealed, is_kind, sha256};
pub use media_type::{kind_of, media_type};
pub use path::check_path;
pub use person::person_here;
pub use problem::{Code, Refusal};
pub use push::{Obstacle, Push, check_files, next_version};
pub use rights::{AGENT_HEADER, Access, Audience, Right, Rights, VisibleTo};
