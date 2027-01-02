//! What leaders can choose for their workers: a harness, its model and its effort, and never anything that widens access.

use std::collections::BTreeMap;

use huxflux_kernel::{Account, Error, Result, find_setting, setting_values};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// Categories of settings in the Agent Client Protocol.
pub(crate) const MODEL: &str = "model";
pub(crate) const EFFORT: &str = "thought_level";
const LONGEST_NOTE: usize = 2000;
const LONGEST_REASON: usize = 500;

/// What the user decides about this, for everything or for one project. What a project leaves out is as for everything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct Choices {
    /// What agents can start others with. Without it, everything that is installed.
    pub allowed: Option<Vec<AllowedHarness>>,
    /// For workers that nobody chose anything for. Without it, they get the harness of their leader.
    pub default: Option<Choice>,
    /// Advice for leaders, such as "Codex for backend, a cheap model for docs". Nothing enforces it.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AllowedHarness {
    pub harness: String,
    /// Without it, only the one that the leader uses itself, or the default if it uses another harness.
    #[serde(default)]
    pub accounts: Option<Vec<Account>>,
    /// In the harness's own words. Without it, all of them.
    pub models: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Choice {
    pub harness: String,
    /// Without one, the usual one where the worker starts.
    #[serde(default)]
    pub account: Option<Account>,
    /// In the harness's own words, like the effort. Without one, the harness decides.
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// What a leader asks for. The rest comes from what applied before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub harness: Option<String>,
    /// By name, as leaders see it.
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Wanted {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A model belongs to its harness and an effort to its model, so neither is kept without the other.
    pub(crate) fn complete(self, before: &Choice, default: Option<&Choice>) -> Choice {
        let harness = self.harness.unwrap_or_else(|| before.harness.clone());
        let base = [Some(before), default].into_iter().flatten().find(|base| base.harness == harness);
        let account = base.and_then(|base| base.account);
        let (model, effort) = base.map_or((None, None), |base| (base.model.clone(), base.effort.clone()));
        let keeps_model = self.model.is_none() || self.model == model;
        Choice {
            harness,
            account,
            model: self.model.or(model),
            effort: self.effort.or_else(|| effort.filter(|_| keeps_model)),
        }
    }
}

impl Choice {
    pub fn settings(&self) -> BTreeMap<String, Value> {
        let both = [(MODEL, &self.model), (EFFORT, &self.effort)];
        both.into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), Value::from(value.clone()?))))
            .collect()
    }

    pub(crate) fn of(harness: &str, settings: &BTreeMap<String, Value>, offered: Option<&Value>) -> Self {
        let chosen = |category: &str| {
            let mut found = settings.iter().filter(|(name, _)| category_of(offered, name) == Some(category));
            found.next().and_then(|(_, value)| value.as_str()).map(ToOwned::to_owned)
        };
        Self { harness: harness.into(), account: None, model: chosen(MODEL), effort: chosen(EFFORT) }
    }
}

/// `model` or `thought_level` if a leader can choose this setting, whatever the harness calls it.
pub(crate) fn category_of(offered: Option<&Value>, name: &str) -> Option<&'static str> {
    let known = offered.and_then(|offered| find_setting(offered, name).ok());
    let category =
        known.map_or(name, |setting| setting.get("category").and_then(Value::as_str).unwrap_or_default());
    [MODEL, EFFORT].into_iter().find(|open| *open == category)
}

impl Choices {
    pub(crate) fn or(self, general: Self) -> Self {
        Self {
            allowed: self.allowed.or(general.allowed),
            default: self.default.or(general.default),
            note: self.note.or(general.note),
        }
    }

    pub(crate) fn allows(&self, harness: &str) -> bool {
        self.allowed.as_ref().is_none_or(|all| all.iter().any(|one| one.harness == harness))
    }

    /// `None` if the user didn't choose any for this harness.
    pub(crate) fn accounts(&self, harness: &str) -> Option<&[Account]> {
        self.allowed.as_ref()?.iter().find(|one| one.harness == harness)?.accounts.as_deref()
    }

    /// `None` if every model of this harness can be used.
    pub(crate) fn models(&self, harness: &str) -> Option<&[String]> {
        self.allowed.as_ref()?.iter().find(|one| one.harness == harness)?.models.as_deref()
    }

    /// The code and text of what is wrong. Without a model, the harness could take one that isn't allowed.
    pub(crate) fn refuse(&self, choice: &Choice) -> Option<(&'static str, String)> {
        let harness = &choice.harness;
        if !self.allows(harness) {
            return Some(("harness_not_allowed", format!("The user doesn't allow {harness} here.")));
        }
        let models = self.models(harness)?;
        match &choice.model {
            Some(model) if models.contains(model) => None,
            Some(model) => {
                Some(("model_not_allowed", format!("The user doesn't allow {model} of {harness} here.")))
            }
            None => Some((
                "model_not_allowed",
                format!("Name a model, because not all of {harness} are allowed."),
            )),
        }
    }
}

pub(crate) fn check_choices(choices: Choices) -> Result<Choices> {
    let note = choices.note.map(|note| note.trim().to_owned()).filter(|note| !note.is_empty());
    let choices = Choices { note, ..choices };
    let is_empty = |one: &AllowedHarness| {
        one.harness.trim().is_empty()
            || one.models.as_ref().is_some_and(Vec::is_empty)
            || one.accounts.as_ref().is_some_and(Vec::is_empty)
    };
    let problem = if choices.note.as_ref().is_some_and(|note| note.len() > LONGEST_NOTE) {
        Some("The note is too long.".into())
    } else if choices.allowed.as_ref().is_some_and(|all| all.is_empty() || all.iter().any(is_empty)) {
        Some("Allow at least one harness, and one model and account of each.".into())
    } else {
        choices.default.as_ref().and_then(|default| choices.refuse(default)).map(|(_, text)| text)
    };
    problem.map_or(Ok(choices), |text: String| Err(Error::invalid("invalid_choices", text)))
}

pub fn check_reason(reason: &str) -> Result<String> {
    let reason = reason.trim();
    if reason.is_empty() || reason.len() > LONGEST_REASON {
        return Err(Error::invalid("reason_missing", "Say in one short sentence why you choose this."));
    }
    Ok(reason.to_owned())
}

/// The names of the values that the harness lists for a setting.
pub(crate) fn listed(offered: Option<&Value>, name: &str) -> Vec<String> {
    let setting = offered.and_then(|offered| find_setting(offered, name).ok());
    let values = setting.map(setting_values).unwrap_or_default();
    values.into_iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn choice(harness: &str, model: Option<&str>, effort: Option<&str>) -> Choice {
        Choice {
            harness: harness.into(),
            account: None,
            model: model.map(ToOwned::to_owned),
            effort: effort.map(ToOwned::to_owned),
        }
    }

    fn wanted(harness: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Wanted {
        let own = |text: Option<&str>| text.map(ToOwned::to_owned);
        Wanted { harness: own(harness), account: None, model: own(model), effort: own(effort) }
    }

    #[test]
    fn what_is_left_out_stays_only_if_it_still_fits() {
        let before = choice("a", Some("m"), Some("high"));
        let default = choice("b", Some("n"), None);
        for (wanted, expected) in [
            (wanted(None, None, None), before.clone()),
            (wanted(None, None, Some("low")), choice("a", Some("m"), Some("low"))),
            (wanted(None, Some("m"), None), before.clone()),
            (wanted(None, Some("other"), None), choice("a", Some("other"), None)),
            (wanted(Some("b"), None, None), default.clone()),
            (wanted(Some("c"), None, Some("low")), choice("c", None, Some("low"))),
        ] {
            assert_eq!(wanted.clone().complete(&before, Some(&default)), expected, "{wanted:?}");
        }
    }

    #[test]
    fn only_what_is_allowed_can_be_chosen() {
        let one = AllowedHarness { harness: "a".into(), accounts: None, models: Some(vec!["m".into()]) };
        let all = AllowedHarness { harness: "b".into(), accounts: None, models: None };
        let choices = Choices { allowed: Some(vec![one, all]), ..Choices::default() };
        for (choice, expected) in [
            (choice("a", Some("m"), None), None),
            (choice("a", Some("n"), None), Some("model_not_allowed")),
            (choice("a", None, None), Some("model_not_allowed")),
            (choice("b", None, None), None),
            (choice("c", None, None), Some("harness_not_allowed")),
        ] {
            assert_eq!(choices.refuse(&choice).map(|(code, _)| code), expected, "{choice:?}");
            assert_eq!(Choices::default().refuse(&choice), None);
        }
    }

    #[test]
    fn a_permission_mode_is_never_open_to_leaders() {
        let offered = json!([
            { "id": "how", "category": "mode" },
            { "id": "brain", "category": "model" },
            { "id": "model", "category": "mode" },
            { "id": "fast" },
        ]);
        let of = |name| category_of(Some(&offered), name);
        assert_eq!((of("brain"), of("how"), of("mode"), of("fast")), (Some(MODEL), None, None, None));
        assert_eq!(of("model"), None, "an ID goes before a category");
        assert_eq!((category_of(None, "mode"), category_of(None, "thought_level")), (None, Some(EFFORT)));
        let settings = BTreeMap::from([("brain".into(), json!("big")), ("how".into(), json!("auto"))]);
        assert_eq!(Choice::of("a", &settings, Some(&offered)), choice("a", Some("big"), None));
    }

    #[test]
    fn choices_that_can_never_work_are_refused() {
        let one = |models| Some(vec![AllowedHarness { harness: "a".into(), accounts: None, models }]);
        let default = Some(choice("a", Some("m"), None));
        for wrong in [
            Choices { allowed: Some(Vec::new()), ..Choices::default() },
            Choices { allowed: one(Some(Vec::new())), ..Choices::default() },
            Choices { allowed: one(Some(vec!["n".into()])), default: default.clone(), note: None },
            Choices { note: Some("x".repeat(LONGEST_NOTE + 1)), ..Choices::default() },
        ] {
            assert_eq!(check_choices(wrong).unwrap_err().code(), "invalid_choices");
        }
        let fine = Choices { allowed: one(None), default, note: Some(" ".into()) };
        assert_eq!(check_choices(fine).unwrap().note, None);
        assert_eq!(check_reason(" ").unwrap_err().code(), "reason_missing");
    }

    #[test]
    fn a_project_decides_before_the_general_choices() {
        let general =
            Choices { note: Some("x".into()), default: Some(choice("a", None, None)), allowed: None };
        let own = Choices { note: Some("y".into()), ..Choices::default() };
        assert_eq!(own.or(general.clone()), Choices { note: Some("y".into()), ..general });
    }
}
