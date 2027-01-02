use std::{fmt, sync::Arc};

use huxflux_sdk as sdk;

pub(crate) type Result<T> = std::result::Result<T, HubProblem>;

/// Why something didn't work. `code` is for the app and never changes, and `text` is for people.
#[derive(Clone, Debug, uniffi::Error)]
pub enum HubProblem {
    Failed { code: String, text: String },
}

/// Keeps one secret in the system's keychain. Both can take their time, because no thread of the app waits.
///
/// An error from `read` is not the same as nothing, which means that there is none yet.
#[uniffi::export(with_foreign)]
pub trait KeyStore: Send + Sync {
    fn read(&self) -> std::result::Result<Option<Vec<u8>>, HubProblem>;
    fn save(&self, secret: Vec<u8>) -> std::result::Result<(), HubProblem>;
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum HubState {
    /// It tries again by itself. `code` and `text` say why it didn't work the last time.
    Connecting {
        code: Option<String>,
        text: Option<String>,
    },
    Connected {
        through_relay: bool,
    },
    /// The hub doesn't know this app any more. Pair again.
    NotPaired,
    /// The relay asks who the user is.
    SignInNeeded {
        relay: String,
    },
    /// The user has to update the app.
    AppTooOld,
}

/// Something new about followed data. The README of the SDK says how to apply it.
#[derive(Debug, uniffi::Enum)]
pub enum Update {
    Whole { json: String, is_fresh: bool, seq: u64 },
    Changed { ids: Option<Vec<String>>, items: Vec<String>, texts: Vec<MoreText>, is_fresh: bool, seq: u64 },
    Refused { code: String, text: String },
}

/// To put at the end of `content.text` of the item with this ID.
#[derive(Debug, uniffi::Record)]
pub struct MoreText {
    pub id: String,
    pub text: String,
}

/// A command that the hub hasn't carried out yet, or has refused.
#[derive(Debug, uniffi::Record)]
pub struct Command {
    pub key: String,
    pub method: String,
    pub path: String,
    pub body: Option<String>,
    pub made_at_ms: i64,
    /// Why it won't be sent again.
    pub problem_code: Option<String>,
    pub problem_text: Option<String>,
}

/// What the user wrote in an artifact, and the hub doesn't have yet.
#[derive(Debug, uniffi::Record)]
pub struct UnsentEdit {
    pub key: String,
    pub artifact: String,
    /// The new words, to offer them if they can't be sent any more.
    pub words: String,
    pub made_at_ms: i64,
    /// Why it won't be sent. It stays in the list until the app forgets it.
    pub problem_code: Option<String>,
    pub problem_text: Option<String>,
}

#[derive(Debug, uniffi::Record)]
pub struct Phone {
    /// The address of the publisher's push service.
    pub service: String,
    /// `apple` or `google`.
    pub platform: String,
    /// The name of the app at Apple or Google.
    pub app: String,
    /// What the system gave the app. Apple's as hexadecimal digits.
    pub token: String,
    /// For a development build on an iPhone.
    pub sandbox: bool,
}

#[derive(Debug, uniffi::Record)]
pub struct Notification {
    pub hub: String,
    pub json: String,
}

/// Reads the `huxflux` of a message that arrived on a phone. It needs no open `Sdk`, and waits for the keychain.
#[uniffi::export]
pub fn open_notification(keys: Arc<dyn KeyStore>, message: String) -> Result<Notification> {
    let sdk::Notification { hub, json } = sdk::open_notification(&Adapter(keys), &message)?;
    Ok(Notification { hub, json })
}

pub(crate) struct Adapter(pub(crate) Arc<dyn KeyStore>);

impl sdk::Keys for Adapter {
    fn read(&self) -> sdk::Result<Option<Vec<u8>>> {
        self.0.read().map_err(Into::into)
    }

    fn save(&self, secret: Vec<u8>) -> sdk::Result<()> {
        self.0.save(secret).map_err(Into::into)
    }
}

impl fmt::Display for HubProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Failed { code, text } = self;
        write!(f, "{text} ({code})")
    }
}

impl std::error::Error for HubProblem {}

/// An exception in the app's own code.
impl From<uniffi::UnexpectedUniFFICallbackError> for HubProblem {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { code: "keys_unavailable".into(), text: error.reason }
    }
}

impl From<sdk::Problem> for HubProblem {
    fn from(problem: sdk::Problem) -> Self {
        Self::Failed { code: problem.code, text: problem.message }
    }
}

impl From<HubProblem> for sdk::Problem {
    fn from(HubProblem::Failed { code, text }: HubProblem) -> Self {
        Self::new(code, text)
    }
}

fn split(problem: Option<sdk::Problem>) -> (Option<String>, Option<String>) {
    problem.map(|problem| (problem.code, problem.message)).unzip()
}

impl From<sdk::HubState> for HubState {
    fn from(state: sdk::HubState) -> Self {
        match state {
            sdk::HubState::Connecting { problem } => {
                let (code, text) = split(problem);
                Self::Connecting { code, text }
            }
            sdk::HubState::Connected { through_relay } => Self::Connected { through_relay },
            sdk::HubState::NotPaired => Self::NotPaired,
            sdk::HubState::SignInNeeded { relay } => Self::SignInNeeded { relay: relay.into() },
            sdk::HubState::AppTooOld => Self::AppTooOld,
        }
    }
}

impl From<sdk::Update> for Update {
    fn from(update: sdk::Update) -> Self {
        match update {
            sdk::Update::Whole { json, is_fresh, seq } => Self::Whole { json, is_fresh, seq },
            sdk::Update::Changed { ids, items, texts, is_fresh, seq } => {
                let texts = texts.into_iter().map(|more| MoreText { id: more.id, text: more.text }).collect();
                Self::Changed { ids, items, texts, is_fresh, seq }
            }
            sdk::Update::Refused(problem) => Self::Refused { code: problem.code, text: problem.message },
        }
    }
}

impl From<sdk::Command> for Command {
    fn from(command: sdk::Command) -> Self {
        let (problem_code, problem_text) = split(command.problem);
        Self {
            key: command.key,
            method: command.method,
            path: command.path,
            body: command.body,
            made_at_ms: command.made_at_ms,
            problem_code,
            problem_text,
        }
    }
}

impl From<sdk::UnsentEdit> for UnsentEdit {
    fn from(edit: sdk::UnsentEdit) -> Self {
        let (problem_code, problem_text) = split(edit.problem);
        Self {
            key: edit.key,
            artifact: edit.artifact,
            words: edit.words,
            made_at_ms: edit.made_at_ms,
            problem_code,
            problem_text,
        }
    }
}

impl From<Phone> for sdk::Phone {
    fn from(phone: Phone) -> Self {
        let Phone { service, platform, app, token, sandbox } = phone;
        Self { service, platform, app, token, sandbox }
    }
}
