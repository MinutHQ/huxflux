//! What happens to unfinished work in a sandbox that goes, as the user chose it.

use huxflux_kernel::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::sandboxes_store;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = SandboxSaving)]
#[serde(deny_unknown_fields)]
pub struct Saving {
    /// Whether a delete saves unfinished work first, and waits if that fails. Otherwise everything is deleted.
    pub on_delete: bool,
    /// Whether unfinished work is saved before a sandbox ends that keeps no files, or whose files get lost.
    pub on_loss: bool,
}

/// For one sandbox. What is missing is as for all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = SandboxSavingChoice)]
#[serde(deny_unknown_fields)]
pub struct SavingChoice {
    #[serde(default)]
    pub on_delete: Option<bool>,
    #[serde(default)]
    pub on_loss: Option<bool>,
}

impl Default for Saving {
    fn default() -> Self {
        Self { on_delete: false, on_loss: true }
    }
}

impl Saving {
    pub(crate) fn unless(self, choice: SavingChoice) -> Self {
        Self {
            on_delete: choice.on_delete.unwrap_or(self.on_delete),
            on_loss: choice.on_loss.unwrap_or(self.on_loss),
        }
    }
}

/// For all sandboxes that have no choice of their own.
pub fn saving(connection: &Connection) -> Result<Saving> {
    Ok(sandboxes_store::saving(connection)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_sandbox_can_differ_from_all() {
        let usual = Saving::default();
        assert_eq!((usual.on_delete, usual.on_loss), (false, true));
        assert_eq!(usual.unless(SavingChoice::default()), usual);
        let one = SavingChoice { on_delete: Some(true), on_loss: None };
        assert_eq!(usual.unless(one), Saving { on_delete: true, on_loss: true });
        let other = SavingChoice { on_delete: None, on_loss: Some(false) };
        assert_eq!(usual.unless(other), Saving { on_delete: false, on_loss: false });
    }
}
