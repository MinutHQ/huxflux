//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{
    Account, AgentId, ConnectionId, EntryId, MachineId, ProjectId, RepositoryId, RequestId, TurnId,
    VersionId, WorkspaceId,
};
use huxflux_protocol::{Failure, TurnEntry, TurnText};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    agents_archiving::Archiving,
    agents_choices::Choices,
    agents_defaults::NewChats,
    agents_doing::Doing,
    agents_emoji::Reaction,
    agents_entries::{ChatTurn, Entry},
    agents_favourites::FavouriteModels,
    agents_model::{AgentFile, Message, MessageState, Question},
    agents_naming::{NameSource, Naming},
    agents_reading::Reading,
    agents_secrets::SecretState,
    agents_usage::UsageLimit,
};

/// What happened with agents and in their conversations.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum AgentEvent {
    /// There is a new agent.
    #[serde(rename = "agent.created")]
    Created {
        name: String,
        name_source: NameSource,
        started_by: Option<AgentId>,
        connection: Option<ConnectionId>,
        copy_of: Option<AgentId>,
    },
    /// An agent has another name.
    #[serde(rename = "agent.renamed")]
    Renamed { name: String, name_source: NameSource },
    /// The user has put it away. It does nothing until it is restored.
    #[serde(rename = "agent.archived")]
    Archived { archived_at_ms: i64 },
    /// It is back from the archive.
    #[serde(rename = "agent.restored")]
    Restored {},
    /// The user pinned it, or no longer.
    #[serde(rename = "agent.pinned_changed")]
    PinnedChanged { pinned_at_ms: Option<i64> },
    /// It goes once its machine has removed the workspace.
    #[serde(rename = "agent.deleting")]
    Deleting {},
    /// Its workspace could not be removed, such as because work would be lost. It stays in the archive.
    #[serde(rename = "agent.deleting_failed")]
    DeletingFailed { failure: Failure },
    /// It is gone, with everything that was said. Earlier events about it are gone too.
    #[serde(rename = "agent.deleted")]
    Deleted {},
    /// Its list of commands changed. Load it again if you show it.
    #[serde(rename = "agent.commands_changed")]
    CommandsChanged { harness: String },
    /// Its settings changed, such as its model. Load them again if you show them.
    #[serde(rename = "agent.settings_changed")]
    SettingsChanged {},
    /// A file that the user asked for has arrived, or could not.
    #[serde(rename = "agent.file_changed")]
    FileChanged(AgentFile),
    /// It used this many more tokens.
    #[serde(rename = "agent.tokens_used")]
    TokensUsed { turn: TurnId, project: Option<ProjectId>, new: u64, cached: u64 },
    /// What it does now. Comes at most every few seconds for each agent, and not when its turn ends.
    #[serde(rename = "agent.doing_changed")]
    DoingChanged { doing: Option<Doing> },
    /// How full its memory is.
    #[serde(rename = "agent.context_changed")]
    ContextChanged { harness: String, tokens: u64, size: Option<u64> },
    /// The user has read more of it, or marked it as unread.
    #[serde(rename = "agent.reading_changed")]
    ReadingChanged(Reading),
    /// Its usage limit was reached, chosen for or is over.
    #[serde(rename = "agent.limit_changed")]
    LimitChanged { usage_limit: Option<UsageLimit> },
    /// It goes on with another coding agent.
    #[serde(rename = "agent.harness_changed")]
    HarnessChanged { harness: String, account: Account },
    /// It works in another place. Load its conversation again. What stays the same is missing.
    #[serde(rename = "agent.moved")]
    Moved { workspace: WorkspaceId, repository: Option<RepositoryId>, machine: Option<MachineId> },
    /// Its files change back to an earlier moment.
    #[serde(rename = "agent.going_back")]
    GoingBack { version: VersionId },
    /// Its files could not change back, so the conversation stays as it was.
    #[serde(rename = "agent.going_back_failed")]
    GoingBackFailed { version: VersionId, failure: Failure },
    /// It shows another version of the conversation. Load that again. `left` is the one it showed before, if that was kept.
    #[serde(rename = "agent.version_changed")]
    VersionChanged { left: Option<VersionId>, files: bool },
    /// The user leaves a failed turn as it is.
    #[serde(rename = "agent.failure_dismissed")]
    FailureDismissed { turn: TurnId },
    /// There is a new message in its queue.
    #[serde(rename = "message.sent")]
    MessageSent(Message),
    /// A message was delivered, cancelled or lost.
    #[serde(rename = "message.changed")]
    MessageChanged { id: EntryId, state: MessageState },
    /// The user or the worker tagged the bot that began this chat, and it gets this entry.
    #[serde(rename = "bot.tagged")]
    BotTagged { entry: EntryId, bot: ConnectionId },
    /// The bot is done with it.
    #[serde(rename = "bot.answered")]
    BotAnswered { entry: EntryId, bot: ConnectionId },
    /// A bot or the worker tagged the user.
    #[serde(rename = "user.tagged")]
    UserTagged { entry: EntryId },
    /// The user leaves that without an answer.
    #[serde(rename = "user.tag_dismissed")]
    MentionDismissed { entry: EntryId },
    /// A bot and the worker wrote each other too much, so this waits for the user.
    #[serde(rename = "talk.held")]
    TalkHeld { entry: EntryId },
    /// They can go on.
    #[serde(rename = "talk.went_on")]
    TalkWentOn {},
    /// The user didn't let them go on.
    #[serde(rename = "talk.ended")]
    TalkEnded {},
    /// A turn began, waits, or ended.
    #[serde(rename = "turn.changed")]
    TurnChanged(ChatTurn),
    /// A new entry at the end of its conversation. `KnownEntry` has the kinds.
    #[serde(rename = "entry.added")]
    EntryAdded(Entry),
    /// Replaces an entry that you have.
    #[serde(rename = "entry.changed")]
    EntryChanged {
        #[serde(flatten)]
        entry: TurnEntry,
        /// When the tool was done, for a `tool_call` that has finished or failed.
        ended_at_ms: Option<i64>,
    },
    /// More text at the end of an entry.
    #[serde(rename = "entry.text")]
    EntryText(TurnText),
    /// The emoji on an entry are these now.
    #[serde(rename = "entry.reactions")]
    EntryReactions { id: EntryId, reactions: Vec<Reaction> },
    /// The user pinned an entry, or no longer.
    #[serde(rename = "entry.pinned")]
    EntryPinned { id: EntryId, pinned_at_ms: Option<i64> },
    /// It asks the user something, and waits. `KnownQuestion` has the kinds.
    #[serde(rename = "question.asked")]
    QuestionAsked(Question),
    /// A question has its answer.
    #[serde(rename = "question.answered")]
    QuestionAnswered { id: RequestId },
    /// It no longer needs the answer.
    #[serde(rename = "question.withdrawn")]
    QuestionWithdrawn { id: RequestId },
    /// It needs something secret.
    #[serde(rename = "secret.asked")]
    SecretAsked { id: RequestId },
    /// The user gave something secret, or not.
    #[serde(rename = "secret.answered")]
    SecretAnswered { id: RequestId, state: SecretState },
    /// What leaders can choose for their workers, in a project or everywhere.
    #[serde(rename = "choices.changed")]
    ChoicesChanged(Choices),
    /// There is something else to choose for this harness, such as a new model.
    #[serde(rename = "harness_settings.changed")]
    HarnessSettingsChanged { machine: MachineId, harness: String },
    /// What the user's new chats start with.
    #[serde(rename = "new_chats.changed")]
    NewChatsChanged(NewChats),
    #[serde(rename = "favourite_models.changed")]
    FavouriteModelsChanged(FavouriteModels),
    /// What happens by itself when a chat is done.
    #[serde(rename = "archiving.changed")]
    ArchivingChanged(Archiving),
    /// How agents get their names.
    #[serde(rename = "naming.changed")]
    NamingChanged(Naming),
}

impl Happened for AgentEvent {}
