//! What a conversation consists of. Newer harnesses and hubs add more, so readers skip what they don't know.

use huxflux_kernel::{AgentId, EntryId, FileHash, RequestId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{Attachment, Author, Tag};

/// Everything that is ever added to a conversation has one of these. `KnownEntry` has what belongs to each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Message,
    Text,
    Thinking,
    ToolCall,
    Plan,
    Notice,
    Compaction,
    Content,
    Copied,
}

impl ItemKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Text => "text",
            Self::Thinking => "thinking",
            Self::ToolCall => "tool_call",
            Self::Plan => "plan",
            Self::Notice => "notice",
            Self::Compaction => "compaction",
            Self::Content => "content",
            Self::Copied => "copied",
        }
    }
}

/// What the entries of a conversation have in `content`, by their `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", content = "content", rename_all = "snake_case")]
pub enum KnownEntry {
    /// A message to the agent, once the agent has it.
    Message(SentMessage),
    /// What the agent says, as Markdown.
    Text(Said),
    /// What the agent thinks, as Markdown.
    Thinking(Words),
    /// The agent uses a tool. The entry changes while that goes on.
    ToolCall(ToolCall),
    /// What the agent plans to do. A turn has one, which changes.
    Plan(Plan),
    /// Something that the user should know, from the harness or from Huxflux.
    Notice(Notice),
    /// The harness made the conversation shorter, so that its model has room again. The chat keeps everything. The
    /// entry changes while that goes on.
    Compaction(Compaction),
    /// Something other than text, such as an image.
    Content(ContentBlock),
    /// Everything before this was copied from another conversation.
    Copied(Copied),
}

impl KnownEntry {
    pub const fn kind(&self) -> ItemKind {
        match self {
            Self::Message(_) => ItemKind::Message,
            Self::Text(_) => ItemKind::Text,
            Self::Thinking(_) => ItemKind::Thinking,
            Self::ToolCall(_) => ItemKind::ToolCall,
            Self::Plan(_) => ItemKind::Plan,
            Self::Notice(_) => ItemKind::Notice,
            Self::Compaction(_) => ItemKind::Compaction,
            Self::Content(_) => ItemKind::Content,
            Self::Copied(_) => ItemKind::Copied,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Words {
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Said {
    pub text: String,
    /// Bots that get this too, and the user if the agent wants an answer.
    #[serde(default)]
    pub tags: Vec<Tag>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SentMessage {
    pub text: String,
    pub files: Vec<Attachment>,
    pub author: Author,
    /// Who it is for. Empty means the worker, as does a tag for it. The worker isn't told about the others.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// The hub wrote it, because the user answered this request.
    pub approval: Option<RequestId>,
    /// The hub wrote it, and this is why, such as `task:tsk_…`.
    pub about: Option<String>,
    /// It was a command of the harness.
    pub command: bool,
    /// What it answers.
    #[serde(default)]
    pub reply_to: Option<Quote>,
}

/// What a message answers, as it was when the message was sent. It stays like that, whatever happens to the entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Quote {
    pub entry: EntryId,
    /// Who wrote that. Missing if it was the agent.
    pub author: Option<Author>,
    /// The start of the entry, or the words of it that the user selected.
    pub text: String,
    /// The user selected these words.
    pub is_part: bool,
    /// Where the entry is in the transcript. Missing if it isn't in the version that the chat shows, such as after
    /// going back to before it. Then show the quote without a way to go there.
    pub position: Option<u64>,
}

/// As the harness reports it, so it can have more fields than these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool_call_id: Option<String>,
    pub title: Option<String>,
    /// What sort of tool it is, such as `read`, `edit`, `execute` or `search`. For an icon. There can be new ones.
    pub kind: Option<String>,
    /// `pending`, `in_progress`, `completed` or `failed`.
    pub status: Option<String>,
    pub content: Option<Vec<ToolContent>>,
    /// The files that it is about.
    pub locations: Option<Vec<ToolPlace>>,
    /// What the tool got. Each tool has its own form.
    pub raw_input: Option<Value>,
    /// What the tool gave back. Each tool has its own form.
    pub raw_output: Option<Value>,
    /// Of a command that has ended, if the harness says it. 0 means that it worked.
    pub exit_code: Option<i64>,
}

/// What a tool call shows. Its `type` says which fields it has: `content` has `content`, and `diff` has `path`,
/// `oldText` and `newText`. There can be new ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolContent {
    #[serde(rename = "type")]
    pub form: String,
    pub content: Option<ContentBlock>,
    pub path: Option<String>,
    /// Missing if the file is new.
    pub old_text: Option<String>,
    pub new_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ToolPlace {
    pub path: String,
    pub line: Option<u32>,
}

/// A piece of content, by its `type`: `text` has `text`, and an `image` has a `file` to load from `/v1/files/{hash}`.
/// There can be new ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContentBlock {
    #[serde(rename = "type")]
    pub form: String,
    pub text: Option<String>,
    pub file: Option<StoredContent>,
    pub mime_type: Option<String>,
    /// Of a `resource_link`.
    pub uri: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StoredContent {
    pub hash: FileHash,
    pub size: u64,
    pub media_type: String,
    /// Of a picture, in pixels. To leave room for it before it is loaded.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Plan {
    pub entries: Vec<PlanStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PlanStep {
    pub content: String,
    /// `pending`, `in_progress` or `completed`.
    pub status: Option<String>,
    /// `high`, `medium` or `low`.
    pub priority: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Notice {
    /// Missing if the harness says it in a way that the hub doesn't know.
    pub text: Option<String>,
}

/// What a harness doesn't report is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Compaction {
    /// `in_progress`, `completed`, `failed` or `cancelled`. There can be new ones.
    pub status: Option<String>,
    /// `user` if it was their command, and `harness` if the conversation got too long.
    pub started_by: Option<String>,
    /// How much the model had to read for each answer before.
    pub tokens_before: Option<u64>,
    /// And how much it is since then.
    pub tokens_after: Option<u64>,
    /// Why it failed.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Copied {
    /// The agent whose conversation it was. Missing if it is from an earlier version of Huxflux.
    pub from: Option<AgentId>,
    /// Where that one worked.
    pub folder: Option<String>,
    /// Whether its files were copied too.
    pub files: Option<bool>,
}

/// What questions have in `content`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KnownQuestion {
    /// The harness wants to do something. Answer with `{"choice": "…"}` and the `optionId` of one of the choices.
    Permission { tool_call: Option<ToolCall>, choices: Vec<PermissionChoice> },
    /// Answer with `{"content": {…}}` and a value for each field, or with `{"content": null}` to decline.
    Form {
        message: Option<String>,
        /// A JSON Schema for an object with the fields. Each is a text, a number, a boolean or a list of choices.
        schema: Value,
        /// The names of the fields, in the order to show them in. Empty if an older machine asked.
        #[serde(default)]
        fields: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PermissionChoice {
    pub option_id: String,
    pub name: String,
    /// `allow_once`, `allow_always`, `reject_once` or `reject_always`. For an icon. There can be new ones.
    pub kind: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A new kind doesn't compile here until it is described.
    fn example(kind: ItemKind) -> KnownEntry {
        let words = || Words { text: "Hi".into() };
        match kind {
            ItemKind::Message => KnownEntry::Message(
                serde_json::from_value(
                    json!({ "text": "Hi", "files": [], "author": { "kind": "user" }, "command": false }),
                )
                .unwrap(),
            ),
            ItemKind::Text => KnownEntry::Text(Said { text: "Hi".into(), tags: Vec::new() }),
            ItemKind::Thinking => KnownEntry::Thinking(words()),
            ItemKind::ToolCall => KnownEntry::ToolCall(serde_json::from_value(json!({})).unwrap()),
            ItemKind::Plan => KnownEntry::Plan(Plan { entries: Vec::new() }),
            ItemKind::Notice => KnownEntry::Notice(Notice { text: None }),
            ItemKind::Compaction => KnownEntry::Compaction(serde_json::from_value(json!({})).unwrap()),
            ItemKind::Content => {
                KnownEntry::Content(serde_json::from_value(json!({ "type": "image" })).unwrap())
            }
            ItemKind::Copied => KnownEntry::Copied(Copied { from: None, folder: None, files: None }),
        }
    }

    #[test]
    fn every_kind_is_described() {
        for kind in [
            ItemKind::Message,
            ItemKind::Text,
            ItemKind::Thinking,
            ItemKind::ToolCall,
            ItemKind::Plan,
            ItemKind::Notice,
            ItemKind::Compaction,
            ItemKind::Content,
            ItemKind::Copied,
        ] {
            assert_eq!(json!(example(kind))["kind"], kind.as_str());
        }
    }

    #[test]
    fn a_kind_has_one_name() {
        for (kind, content) in [
            ("text", json!({ "text": "Hi" })),
            ("tool_call", json!({ "toolCallId": "1", "_from_the_future": {} })),
            ("plan", json!({ "entries": [] })),
            ("notice", json!({ "text": "Hi" })),
            ("content", json!({ "type": "image" })),
            ("copied", json!({ "from": null })),
        ] {
            let known: KnownEntry =
                serde_json::from_value(json!({ "kind": kind, "content": content })).unwrap();
            assert_eq!(known.kind().as_str(), kind);
        }
    }
}
