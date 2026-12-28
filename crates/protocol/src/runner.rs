use huxflux_kernel::{AgentId, CommandId, SpoolId, TurnId};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

/// The runner carried out a command. It must remember the command until the hub acknowledges this event.
pub const COMMAND_DONE: &str = "command.done";
pub const COMMAND_FAILED: &str = "command.failed";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunnerMessage {
    Hello(Hello),
    Event(RunnerEvent),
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
    #[serde(default)]
    pub running: Vec<RunningAgent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningAgent {
    pub agent: AgentId,
    /// Which placement of the agent this is. An older one must be stopped.
    pub lease: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunnerEvent {
    /// Always increases. A gap means the runner dropped streamed text to save disk space.
    pub seq: u64,
    pub kind: String,
    /// The command this is the result of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandId>,
    #[serde(default)]
    pub data: serde_json::Value,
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
