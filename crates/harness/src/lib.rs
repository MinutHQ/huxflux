//! Runs coding agents over the Agent Client Protocol (ACP). A harness is a program that speaks it.

mod acp_connection;
mod acp_messages;
mod harness_accounts;
mod harness_apart;
mod harness_archive;
mod harness_ask;
mod harness_commands;
mod harness_compaction;
mod harness_definition;
mod harness_exit;
mod harness_keychain;
mod harness_message;
mod harness_opening;
mod harness_question;
mod harness_reader;
mod harness_retelling;
mod harness_session;
mod harness_transcript;
mod harness_usage;

pub use harness_accounts::Accounts;
pub use harness_apart::Apart;
pub use harness_archive::{Archive, SavedConversation, SavedConversations};
pub use harness_ask::{Answer, ask};
pub use harness_definition::{
    Harness, Harnesses, LoginAt, Needs, OwnFolder, Questions, SharedLogin, ToolsAs, Uses,
};
pub use harness_keychain::Keychain;
pub use harness_message::{AttachedFile, Message};
pub use harness_opening::{Launch, Start, ToolServer};
pub use harness_retelling::Said;
pub use harness_session::{Added, Session};
pub use harness_transcript::{Ended, Output};
pub use harness_usage::{AnswerTokens, Context};
