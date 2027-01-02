//! What the user's own new chats start with. What leaders choose from is in `agents_choices`.

use std::collections::BTreeMap;

use huxflux_kernel::{Error, Result, check_name, find_setting};
use huxflux_policy::Caller;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{agents_defaults_store, agents_harness_store::offered_to_others, agents_model::NewAgent};

/// The coding agent and settings for new chats that name none. Accounts have defaults of their own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct NewChats {
    /// Without one, each new chat has to name its own.
    pub harness: Option<String>,
    /// For this harness, by ID or category, such as `model`, `thought_level` or `mode`.
    pub settings: BTreeMap<String, Value>,
}

/// What the user's new chats start with if they name no coding agent.
pub fn new_chats(connection: &Connection) -> Result<NewChats> {
    agents_defaults_store::defaults(connection)
}

pub(crate) fn checked(new: NewChats) -> Result<NewChats> {
    let harness = new.harness.as_deref().map(check_name).transpose()?.map(ToOwned::to_owned);
    if harness.is_none() && !new.settings.is_empty() {
        let text = "Choose a coding agent first, because each has its own settings.";
        return Err(Error::invalid("no_harness", text));
    }
    Ok(NewChats { harness, ..new })
}

/// The settings that were asked for win, also if they have another name for the same one.
pub(crate) fn complete(connection: &Connection, caller: Caller, new: &mut NewAgent) -> Result<()> {
    if caller != Caller::User {
        return Err(Error::invalid("no_harness", "Name a coding agent in `harness`."));
    }
    let NewChats { harness, settings } = new_chats(connection)?;
    let text = "Name a coding agent, or choose a default for new chats.";
    new.harness = harness.ok_or_else(|| Error::invalid("no_harness", text))?;
    let offered = offered_to_others(connection, new.machine, &new.harness)?;
    let id_of = |name: &str| {
        let known = offered.as_ref().and_then(|offered| find_setting(offered, name).ok());
        let id = known.and_then(|setting| setting.get("id")?.as_str());
        id.unwrap_or(name).to_owned()
    };
    for (name, value) in settings {
        if !new.settings.keys().any(|asked| id_of(asked) == id_of(&name)) {
            new.settings.insert(name, value);
        }
    }
    Ok(())
}
