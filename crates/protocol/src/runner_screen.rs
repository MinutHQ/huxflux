//! Watching and using a screen on a machine, such as an agent's browser. Asked and answered like the other questions
//! to a machine, so nothing about it is saved.

use std::fmt;

use huxflux_kernel::{ClientId, WorkspaceId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub const WATCH_SCREEN: &str = "watch_screen";
pub const TAKE_SCREEN: &str = "take_screen";
pub const LEAVE_SCREEN: &str = "leave_screen";
pub const USE_SCREEN: &str = "use_screen";

/// The browser of an agent was opened or closed.
pub const WORKSPACE_BROWSER: &str = "workspace.browser";

/// Which screen, and who asks. Content of `take_screen` and `leave_screen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenPlace {
    pub workspace: WorkspaceId,
    pub client: ClientId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchScreen {
    #[serde(flatten)]
    pub place: ScreenPlace,
    /// The `number` that the client has. Without one, the answer comes at once.
    pub after: Option<u64>,
    /// How long to wait if there is nothing new.
    pub wait_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UseScreen {
    #[serde(flatten)]
    pub place: ScreenPlace,
    pub inputs: Vec<ScreenInput>,
}

/// What a client sees now. What came between two answers is left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Screen {
    /// Send it as `after` with the next request.
    pub number: u64,
    pub state: ScreenState,
    /// Why there is no picture, for people to read.
    pub reason: Option<String>,
    /// Of the page that is shown. It can have something private in it.
    pub address: Option<String>,
    /// What the agent did last, without what it typed.
    #[schema(example = "click e7")]
    pub action: Option<String>,
    /// What the page asks and waits for. It is in no picture, and only told while a user has control.
    pub dialog: Option<ScreenDialog>,
    pub control: Control,
    /// Missing if the client has the newest one already.
    pub picture: Option<Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScreenState {
    Starting,
    Running,
    /// Its machine isn't connected to the hub. The agent can still be using it.
    Unreachable,
    Stopped,
    Failed,
}

/// Who can use it now. Everybody else only watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Agent,
    You,
    /// Another client of the user. Taking control is still possible.
    AnotherClient,
}

/// The words are the page's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ScreenDialog {
    pub message: String,
    /// It wants a text, and not only a yes or no.
    pub wants_text: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Picture {
    /// The size that positions of inputs refer to. The picture itself can be smaller.
    pub width: u32,
    pub height: u32,
    #[schema(example = "image/jpeg")]
    pub media_type: String,
    pub base64: String,
}

/// Pictures can show anything, so they stay out of logs.
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// One thing that a person did. Positions are in the picture's `width` and `height`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScreenInput {
    /// The mouse moved, with `held` while a button is down.
    Move {
        x: f64,
        y: f64,
        #[serde(default)]
        held: Option<MouseButton>,
    },
    Press(Click),
    Release(Click),
    Scroll {
        x: f64,
        y: f64,
        right: f64,
        down: f64,
    },
    /// All fingers that are on the screen after this happened, so none after the last `end`.
    Touch {
        phase: TouchPhase,
        fingers: Vec<Finger>,
    },
    KeyDown(Key),
    KeyUp(Key),
    /// Whole text, as the keyboard of a phone gives it, or from the clipboard.
    Text {
        text: Typed,
    },
    /// Go to an address that starts with `http://` or `https://`. The worker's limits apply. Like `back`, `accept` and
    /// `dismiss`, it has to be alone in its request, and is only begun when the answer comes.
    Open {
        #[schema(example = "https://example.com/")]
        address: Typed,
    },
    Back,
    /// Answer the page's dialog with yes, or with a text.
    Accept {
        #[serde(default)]
        text: Option<Typed>,
    },
    Dismiss,
}

impl ScreenInput {
    /// What the browser does as a whole, unlike a key or a finger.
    pub fn is_step(&self) -> bool {
        matches!(self, Self::Open { .. } | Self::Back | Self::Accept { .. } | Self::Dismiss)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Click {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub button: MouseButton,
    /// 2 for the second click of a double click.
    #[serde(default = "once")]
    pub clicks: u8,
    #[serde(default)]
    pub with: Modifiers,
}

fn once() -> u8 {
    1
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TouchPhase {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Finger {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Key {
    /// As browsers name it in `KeyboardEvent.key`, such as `Enter` or `a`.
    pub key: Typed,
    #[serde(default)]
    pub with: Modifiers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a key of its own")]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Content of a `workspace.browser` event. It doesn't say what is open there, because events are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceBrowser {
    pub workspace: WorkspaceId,
    pub is_open: bool,
}

/// What a person typed, which can be a password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(value_type = String)]
pub struct Typed(pub String);

/// Never shows it, so it can't reach a log.
impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Typed(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_typed_or_shown_is_in_no_debug_text() {
        let inputs = r#"[{ "type": "text", "text": "hunter2" }, { "type": "key_down", "key": "hunter2" },
            { "type": "press", "x": 1, "y": 2.5 }]"#;
        let inputs: Vec<ScreenInput> = serde_json::from_str(inputs).unwrap();
        let picture =
            Picture { width: 1, height: 2, media_type: "image/jpeg".into(), base64: "hunter2".into() };
        let shown = format!("{inputs:?} {picture:?}");
        assert!(!shown.contains("hunter2") && shown.contains("clicks: 1"), "{shown}");
        assert!(serde_json::to_string(&inputs).unwrap().contains("hunter2"));
    }
}
