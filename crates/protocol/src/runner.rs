use huxflux_kernel::{CommandId, Error, Result, SpoolId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{LiveAnswer, LiveQuestion};

pub const PROTOCOL_VERSION: u32 = 2;

/// The runner carried out a command. It must remember the command until the hub acknowledges this event.
pub const COMMAND_DONE: &str = "command.done";
pub const COMMAND_FAILED: &str = "command.failed";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunnerMessage {
    Hello(Hello),
    Event(RunnerEvent),
    Answer(LiveAnswer),
    Pong,
}

/// Always the runner's first message, whichever side opened the connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub version: String,
    /// Changes when the runner starts a new event buffer.
    pub spool: SpoolId,
    /// The highest number given to an event in this buffer, or 0.
    pub newest_event: u64,
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Lets an app see that it runs on the same computer. Missing if the system has no ID for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunnerEvent {
    /// Always increases.
    pub seq: u64,
    pub kind: String,
    /// The command this is the result of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandId>,
    #[serde(default)]
    pub data: serde_json::Value,
}

impl RunnerEvent {
    /// Fails with an error that skips the event, because sending it again would not help.
    pub fn content<T: DeserializeOwned>(&self) -> Result<T> {
        T::deserialize(&self.data)
            .map_err(|error| Error::invalid("invalid_event", format!("{}: {error}", self.kind)))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    /// The runner continues with the events after this one.
    Welcome {
        last_event: u64,
    },
    /// The runner may delete events up to and including this one.
    Ack {
        last_event: u64,
    },
    Command(RunnerCommand),
    Ask(LiveQuestion),
    Ping,
    Refused {
        code: String,
        message: String,
    },
}

/// Can arrive more than once. A runner that already did it must not do it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunnerCommand {
    pub id: CommandId,
    pub kind: String,
    pub data: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_have_a_flat_and_stable_form() {
        let text = r#"{"type":"event","seq":7,"kind":"turn.finished","data":{"a":1}}"#;
        let event = RunnerEvent {
            seq: 7,
            kind: "turn.finished".into(),
            command: None,
            data: serde_json::json!({ "a": 1 }),
        };
        assert_eq!(serde_json::to_string(&RunnerMessage::Event(event.clone())).ok().as_deref(), Some(text));
        assert_eq!(serde_json::from_str(text).ok(), Some(RunnerMessage::Event(event)));
        assert_eq!(serde_json::to_string(&HubMessage::Ping).ok().as_deref(), Some(r#"{"type":"ping"}"#));
    }
}
