use huxflux_kernel::{Error, MachineId, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The versions of the earlier database that can be read. An earlier server upgrades its own when it starts.
pub(crate) const OLDEST: i64 = 40;
pub(crate) const NEWEST: i64 = 41;

/// More would hide what matters.
const MOST_ODD: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Repository,
    Agent,
    Task,
    Settings,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Repository => "repository",
            Self::Agent => "agent",
            Self::Task => "task",
            Self::Settings => "settings",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NewImport {
    /// Where the earlier version keeps its data, on the computer that the hub runs on.
    pub folder: String,
    /// The machine that the repositories are on. It must be the same computer.
    pub machine: MachineId,
}

/// Something that isn't as expected. It is imported as well as it can be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Odd {
    /// Such as the name of a conversation.
    pub about: String,
    pub problem: String,
}

impl Odd {
    pub(crate) fn new(about: impl Into<String>, problem: impl Into<String>) -> Self {
        Self { about: about.into(), problem: problem.into() }
    }
}

/// The first ones, and how many more there are.
pub(crate) fn shortened(mut odd: Vec<Odd>) -> Vec<Odd> {
    let more = odd.len().saturating_sub(MOST_ODD);
    if more > 0 {
        odd.truncate(MOST_ODD);
        odd.push(Odd::new("And more", format!("There are {more} others like these.")));
    }
    odd
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Counts {
    pub repositories: usize,
    pub conversations: usize,
    pub tasks: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct LeftOut {
    pub what: String,
    pub count: u64,
    pub why: String,
}

/// What an import would do now. Nothing has changed yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ImportPreview)]
pub struct Preview {
    pub new: Counts,
    /// What an earlier import made. It is left as it is now.
    pub already: Counts,
    /// In all conversations that are new.
    pub messages: u64,
    /// So many new conversations go on in the folder that they have.
    pub stay: usize,
    /// So many get a folder of their own with their first message. They start with the work that was saved on their
    /// branch.
    pub move_out: usize,
    pub left_out: Vec<LeftOut>,
    /// What the user has to enter again. Never has a value.
    pub again: Vec<String>,
    pub odd: Vec<Odd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportState {
    Running,
    Done,
    /// What was imported stays. Start it again to go on.
    Failed,
}

impl ImportState {
    pub(crate) const ALL: [Self; 3] = [Self::Running, Self::Done, Self::Failed];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// The last import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Import {
    pub folder: String,
    pub machine: MachineId,
    pub state: ImportState,
    /// Of `total` things. Both are 0 until the data was read.
    pub done: u64,
    pub total: u64,
    /// Why it failed.
    pub problem: Option<String>,
    /// What could not be imported, and why.
    pub odd: Vec<Odd>,
    /// All that this hub has from the earlier version, also from imports before.
    pub imported: Counts,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

pub(crate) fn check_version(found: Option<i64>) -> Result<()> {
    match found {
        None => Err(Error::invalid("not_earlier_data", "This isn't a database of an earlier Huxflux.")),
        Some(found) if found < OLDEST => {
            let text = "This data is from an old version. Update the earlier Huxflux, start it once and stop it \
                        again. That upgrades its data. Then try again.";
            Err(Error::conflict("too_old", text))
        }
        Some(found) if found > NEWEST => {
            let text = "This data is from a version that this hub doesn't know yet. Update the hub first.";
            Err(Error::conflict("too_new", text))
        }
        Some(_) => Ok(()),
    }
}

/// Only what is worth telling again: each percent.
pub(crate) fn is_news(done: u64, total: u64) -> bool {
    let percent = |done: u64| (done * 100).checked_div(total);
    percent(done) != percent(done.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_versions_are_read() {
        let code = |found| check_version(found).map_err(|error| error.code());
        assert_eq!(code(None), Err("not_earlier_data"));
        assert_eq!(code(Some(OLDEST - 1)), Err("too_old"));
        assert_eq!((code(Some(OLDEST)), code(Some(NEWEST))), (Ok(()), Ok(())));
        assert_eq!(code(Some(NEWEST + 1)), Err("too_new"));
    }

    #[test]
    fn a_long_import_tells_at_most_a_hundred_times() {
        assert_eq!((1..=5000).filter(|done| is_news(*done, 5000)).count(), 100);
        assert_eq!((1..=3).filter(|done| is_news(*done, 3)).count(), 3);
        assert!(!is_news(0, 0));
    }

    #[test]
    fn a_long_list_says_how_many_are_missing() {
        let odd = vec![Odd::new("a", "b"); 203];
        let short = shortened(odd);
        assert_eq!((short.len(), short[200].problem.as_str()), (201, "There are 3 others like these."));
        assert_eq!(shortened(vec![Odd::new("a", "b")]).len(), 1);
    }
}
