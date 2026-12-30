//! GitHub, following the code host standard. It only translates. The rules are in `pulls`.

mod github_address;
mod github_answer;
mod github_changes;
mod github_connection;
mod github_details;
mod github_host;
mod github_open;
mod github_program;
mod github_query;

pub use github_address::split as split_address;
pub use github_connection::{Ask, Connection, Reply};
pub use github_host::Github;
pub use github_program::Program;
