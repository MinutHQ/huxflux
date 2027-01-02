//! Public message types. No logic and no I/O, so any client could be generated from this crate.

mod ability;
mod author;
mod credentials;
mod event;
mod host;
mod known;
mod limits;
mod runner;
mod runner_accounts;
mod runner_changes;
mod runner_chats;
mod runner_chrome;
mod runner_crashes;
mod runner_gates;
mod runner_harnesses;
mod runner_live;
mod runner_merge;
mod runner_offers;
mod runner_processes;
mod runner_repositories;
mod runner_saves;
mod runner_screen;
mod runner_send;
mod runner_servers;
mod runner_setup;
mod runner_updates;
mod runner_usage;
mod runner_work;

pub use ability::Ability;
pub use author::{Author, BotAuthor, Tag};
pub use credentials::{
    CredentialHeader, FORGET_CREDENTIAL, ForgetCredential, NO_SECRET, ReadableSecret, UsedCredential,
};
pub use event::Event;
pub use host::{Host, plain_name};
pub use known::{
    Compaction, ContentBlock, Copied, ItemKind, KnownEntry, KnownQuestion, Notice, PermissionChoice, Plan,
    PlanStep, Quote, Said, SentMessage, StoredContent, ToolCall, ToolContent, ToolPlace, Words,
};
pub use limits::{AccessLevel, AccessWay, Browser, KnownAccess, Limits, MACHINE_ACCESS, Network, RunsIn};
pub use runner::{
    COMMAND_DONE, COMMAND_FAILED, Hello, HubMessage, PROTOCOL_VERSION, RunnerCommand, RunnerEvent,
    RunnerMessage,
};
pub use runner_accounts::{NO_SIGN_OUT, OPEN_SIGN_IN, OpenSignIn, SIGN_OUT, SignOut};
pub use runner_changes::{
    Change, ChangeKind, FOLLOW_CHANGES, FollowChanges, Lines, READ_CHANGES, ReadChanges, WORKSPACE_CHANGES,
    WorkspaceChanges,
};
pub use runner_chats::{
    ChatEntry, ChatList, ChatOnMachine, ChatPart, ChatRepository, LIST_CHATS, ListChats, READ_CHAT, ReadChat,
    has_words,
};
pub use runner_chrome::{
    CHROME_CHANGED, CHROME_STATE, CONNECT_CHROME, ChromeCode, ChromeState, FORGET_CHROME, USE_SITE,
};
pub use runner_crashes::{
    CRASH_REPORTED, CrashEnd, CrashPanic, CrashReport, CrashedPart, FORGET_CRASH, ForgetCrash,
};
pub use runner_gates::{CommandGate, GateResult, GatesDone, RUN_GATES, RunGates, Unfit};
pub use runner_harnesses::{SET_HARNESSES, SetHarnesses};
pub use runner_live::{
    CLOSE_TERMINAL, COLLECT_FILES, CollectFiles, CollectedFile, CollectedFiles, EntryKind, FIND_FILES,
    FIND_IN_REPOSITORY, FileContent, FindFiles, FindInRepository, FolderEntry, FolderList, FoundFiles,
    LIST_FOLDER, LIST_TERMINALS, LOOK_FOR_PROCESSES, ListTerminals, LiveAnswer, LiveQuestion, OPEN_TERMINAL,
    OpenTerminal, READ_FILE, READ_TERMINAL, RESIZE_TERMINAL, ReadTerminal, ResizeTerminal, Search, Shown,
    StillRunning, Terminal, TerminalEnd, TerminalOutput, TerminalPlace, TerminalRuns, TerminalSize,
    WRITE_TERMINAL, WorkspacePath, WriteTerminal,
};
pub use runner_merge::{MERGE, Merge, MergeDone, UPDATE_WORK, UpdateWith, UpdateWork, UpdatedWork};
pub use runner_offers::{AGENT_COMMANDS, AgentCommands, CommandSource, OfferedCommand};
pub use runner_processes::{
    LIST_PROCESSES, ListProcesses, OpenPort, PortReach, RunningProcess, STOP_PROCESS, STOP_PROGRAMS,
    StartedBy, StopProcess, StopPrograms, WORKSPACE_PROCESSES, WorkspaceProcesses,
};
pub use runner_repositories::{CHECK_FOLDER, CheckFolder, LIST_LINES, LineList, ListLines, RepositoryLine};
pub use runner_saves::{
    CopyFiles, FORK_FAILED, RESTORE_FILES, RestoreFiles, SESSION_LOST, TURN_CURSOR, TURN_SAVED, TurnCursor,
    TurnSaved,
};
pub use runner_screen::{
    Click, Control, Finger, Key, LEAVE_SCREEN, Modifiers, MouseButton, Picture, Screen, ScreenDialog,
    ScreenInput, ScreenPlace, ScreenState, TAKE_SCREEN, TouchPhase, Typed, USE_SCREEN, UseScreen,
    WATCH_SCREEN, WORKSPACE_BROWSER, WatchScreen, WorkspaceBrowser,
};
pub use runner_send::{
    COMMIT_WORK, CommitWork, CommittedWork, Effort, Moment, PUSH_WORK, PushedWork, Restore, SAVE_WORK,
    STOP_CHECKS, SaveWork, SavedFile, SavedWork, WorkspacePlace,
};
pub use runner_servers::{
    CLOSE_STREAM, CONNECT_SERVER, ConnectServer, FIND_SERVER, FindServer, FoundServer, LARGEST_PART,
    READ_STREAM, READ_WAIT_MS, SHOW_PLACE, ServerStream, ShownPlace, StreamPart, WRITE_STREAM, WriteStream,
};
pub use runner_setup::{RUN_SETUP, RunSetup, SetupDone};
pub use runner_updates::{MachineUpdate, SignedRelease, UPDATE_MACHINE, UpdateMachine, UpdateStep};
pub use runner_usage::{
    Cost, HARNESS_LIMITS, HarnessLimits, LimitPool, Meter, TURN_CONTEXT, TURN_COST, TURN_TOKENS, TokenUse,
    TurnContext, TurnCost, TurnTokens,
};
pub use runner_work::{
    AGENT_SETTINGS, AGENT_TITLE, AGENT_TOKEN, ANSWER, ASK, AgentSettings, AgentTitle, AgentToken, Answered,
    Ask, Attachment, FETCH_FILE, Failure, FetchFile, GiveAnswer, HARNESSES, Handover, Input, KnownHarness,
    KnownHarnesses, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, Published, REMOVE_WORKSPACE, RENAME_LINE,
    RUNNING, RemoveWorkspace, RenameLine, RepositorySource, Running, SEND_INPUT, START_TURN, STOP_TURN,
    SendInput, StartTurn, StopTurn, TURN_ASKED, TURN_ENDED, TURN_ENTRY, TURN_TEXT, TURN_WITHDRAWN, TurnAsked,
    TurnEnded, TurnEntry, TurnStarted, TurnText, TurnWithdrawn, WORKSPACE_LINE, WORKSPACE_PUBLISHED,
    WorkspaceLine, WorkspacePrepared, WorkspacePublished,
};
