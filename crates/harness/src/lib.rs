//! Runs coding agents over the Agent Client Protocol (ACP). A harness is a program that speaks it.

mod acp_connection;
mod acp_messages;
mod harness_definition;
mod harness_question;
mod harness_session;
mod harness_settings;
mod harness_transcript;

pub use harness_definition::{Harness, Harnesses, Uses};
pub use harness_session::{Added, Session, Start};
pub use harness_transcript::{Ended, Output};
