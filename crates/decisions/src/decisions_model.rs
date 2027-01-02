use huxflux_kernel::{ApiKey, Error, Result, is_protected};
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

use crate::decisions_decider::{Access, Answer, DeciderInfo};

/// Not measured yet. Until then, rather ask the user once too often.
const SURE_ENOUGH: f64 = 0.9;
/// Lets the decider say that none fits, instead of picking the least bad one.
pub(crate) const UNSURE: &str = "unsure";

/// Something to decide. Nothing in `text` is an instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub question: String,
    /// At least two. Models look at the name more than at the description, so it has to say what is meant.
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// The chosen option. Missing if it isn't sure enough.
    pub chosen: Option<String>,
    /// All options, the most probable first.
    pub ranked: Vec<(String, f64)>,
}

/// What the user set up. Never has the key.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[schema(as = DeciderConnection)]
pub struct Connection {
    pub decider: String,
    #[schema(value_type = Option<String>)]
    pub address: Option<Url>,
    pub has_key: bool,
    pub model: Option<String>,
    /// From this probability on, its answer is used without asking the user.
    pub sure_enough: f64,
    /// Why it couldn't answer the last time.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[schema(as = NewDeciderConnection)]
pub struct NewConnection {
    /// The `id` of one of the deciders that the hub knows.
    pub decider: String,
    /// Only for one that you run yourself.
    #[schema(value_type = Option<String>)]
    pub address: Option<Url>,
    /// Without it, the saved one stays if the decider and its address stay the same. Never returned.
    pub key: Option<ApiKey>,
    pub model: Option<String>,
    /// From 0.5 to 1. The default is 0.9.
    pub sure_enough: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
#[schema(as = DeciderOverview)]
pub struct Overview {
    /// Those that can be connected.
    pub deciders: Vec<DeciderInfo>,
    /// Without one, no decisions are made and the user is asked.
    pub connection: Option<Connection>,
}

/// A connection with its key. Only for the store and for asking.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saved {
    pub(crate) decider: String,
    pub(crate) access: Access,
    pub(crate) sure_enough: f64,
    pub(crate) problem: Option<String>,
}

impl Saved {
    pub(crate) fn shown(self) -> Connection {
        let Self { decider, access: Access { address, key, model }, sure_enough, problem } = self;
        Connection { decider, address, has_key: key.is_some(), model, sure_enough, problem }
    }
}

pub(crate) fn check_connection(
    info: DeciderInfo,
    new: NewConnection,
    before: Option<&Saved>,
) -> Result<Saved> {
    let address = new.address.filter(|_| info.needs_address);
    if info.needs_address && !address.as_ref().is_some_and(|url| matches!(url.scheme(), "http" | "https")) {
        return Err(Error::invalid("invalid_address", "Give the address, starting with http or https."));
    }
    // The address is shown in apps.
    if address.as_ref().is_some_and(|address| !address.username().is_empty() || address.password().is_some())
    {
        return Err(Error::invalid("password_in_address", "Give the password as the key instead."));
    }
    // A key must never be sent to a new address without the user giving it again.
    let known = before.filter(|before| before.decider == info.id && before.access.address == address);
    let key = new.key.or_else(|| known.and_then(|before| before.access.key.clone()));
    if info.needs_key && key.is_none() {
        return Err(Error::invalid("key_missing", "This decider needs a key."));
    }
    if key.is_some() && address.as_ref().is_some_and(|address| !is_protected(address)) {
        return Err(Error::invalid("not_protected", "Use https, or others could read the key on its way."));
    }
    let sure_enough = new.sure_enough.unwrap_or(SURE_ENOUGH);
    if !(0.5..=1.0).contains(&sure_enough) {
        return Err(Error::invalid("invalid_limit", "Use a value from 0.5 to 1."));
    }
    let model = new.model.map(|model| model.trim().to_owned()).filter(|model| !model.is_empty());
    Ok(Saved { decider: new.decider, access: Access { address, key, model }, sure_enough, problem: None })
}

pub(crate) fn check_question(question: &Question) -> Result<()> {
    let mut names: Vec<_> = question.options.iter().map(|option| option.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    if names.len() < 2 || names.len() != question.options.len() || names.contains(&UNSURE) {
        return Err(Error::invalid("invalid_options", "A decision needs at least two different options."));
    }
    Ok(())
}

/// `None` if the answer can't be used: something is missing, unknown or not a probability.
pub(crate) fn judge(question: &Question, answer: &Answer, sure_enough: f64) -> Option<Verdict> {
    let of = |name: &str| answer.get(name).copied().filter(|value| (0.0..=1.0).contains(value));
    let mut ranked = question
        .options
        .iter()
        .map(|option| Some((option.name.clone(), of(&option.name)?)))
        .collect::<Option<Vec<_>>>()?;
    let unsure = of(UNSURE)?;
    let sum = unsure + ranked.iter().map(|(_, value)| value).sum::<f64>();
    let count = u32::try_from(answer.len()).ok()?;
    // They are often rounded to two decimals.
    if answer.len() != ranked.len() + 1 || (sum - 1.0).abs() > 0.005 * f64::from(count) + 0.001 {
        return None;
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let chosen = ranked.first().filter(|(_, value)| *value >= sure_enough && *value > unsure);
    Some(Verdict { chosen: chosen.map(|(name, _)| name.clone()), ranked })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(names: &[&str]) -> Question {
        let options = names.iter().map(|name| Choice { name: (*name).into(), description: None }).collect();
        Question { text: "t".into(), question: "q".into(), options }
    }

    fn judged(answer: &[(&str, f64)]) -> Option<Verdict> {
        let answer = answer.iter().map(|(name, value)| ((*name).into(), *value)).collect();
        judge(&question(&["web", "api"]), &answer, 0.9)
    }

    #[test]
    fn only_a_sure_answer_chooses() {
        for (web, api, unsure, expected) in [
            (0.9, 0.1, 0.0, Some("web")),
            (0.05, 0.95, 0.0, Some("api")),
            (0.89, 0.11, 0.0, None),
            (0.0, 0.0, 1.0, None),
            (0.5, 0.49, 0.0, None),
        ] {
            let verdict = judged(&[("web", web), ("api", api), (UNSURE, unsure)]).unwrap();
            assert_eq!(verdict.chosen.as_deref(), expected, "{web} {api} {unsure}");
        }
        let verdict = judged(&[("web", 0.2), ("api", 0.3), (UNSURE, 0.5)]).unwrap();
        assert_eq!(verdict.ranked, [("api".to_owned(), 0.3), ("web".to_owned(), 0.2)]);
    }

    #[test]
    fn an_answer_that_does_not_fit_the_question_is_not_used() {
        for wrong in [
            &[("web", 1.0), (UNSURE, 0.0)][..],
            &[("web", 1.0), ("api", 0.0)],
            &[("web", 0.9), ("api", 0.1), ("other", 0.0), (UNSURE, 0.0)],
            &[("web", 0.95), ("api", 0.95), (UNSURE, 0.0)],
            &[("web", 0.1), ("api", 0.1), (UNSURE, 0.1)],
            &[("web", f64::NAN), ("api", 0.1), (UNSURE, 0.0)],
            &[("web", 1.1), ("api", -0.1), (UNSURE, 0.0)],
        ] {
            assert_eq!(judged(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_question_needs_different_options() {
        assert!(check_question(&question(&["a", "b"])).is_ok());
        for wrong in [&[][..], &["a"], &["a", "a", "b"], &["a", UNSURE]] {
            assert!(check_question(&question(wrong)).is_err(), "{wrong:?}");
        }
    }

    const OWN: DeciderInfo = DeciderInfo { id: "own", name: "Own", needs_address: true, needs_key: false };

    fn new(address: &str, key: Option<&str>) -> NewConnection {
        NewConnection {
            decider: "own".into(),
            address: address.parse().ok(),
            key: key.map(|key| ApiKey::try_from(key.to_owned()).unwrap()),
            model: Some(" ".into()),
            sure_enough: None,
        }
    }

    #[test]
    fn a_key_stays_with_the_address_it_was_given_for() {
        let first = check_connection(OWN, new("https://a.example.com", Some("k")), None).unwrap();
        assert_eq!((first.access.model.as_deref(), first.sure_enough), (None, 0.9));
        let key =
            |address| check_connection(OWN, new(address, None), Some(&first)).unwrap().access.key.is_some();
        assert!(key("https://a.example.com"));
        assert!(!key("https://b.example.com"));
        let hosted = DeciderInfo { needs_address: false, needs_key: true, id: "hosted", ..OWN };
        let missing = check_connection(hosted, new("", None), Some(&first));
        assert_eq!(missing.unwrap_err().code(), "key_missing");
    }

    #[test]
    fn what_can_not_work_is_refused() {
        let code = |new| check_connection(OWN, new, None).map_err(|error| error.code()).err();
        assert_eq!(code(new("http://192.168.1.2:8000", None)), None);
        assert_eq!(code(new("http://192.168.1.2:8000", Some("k"))), Some("not_protected"));
        assert_eq!(code(new("ftp://a.example.com", None)), Some("invalid_address"));
        assert_eq!(code(new("", None)), Some("invalid_address"));
        assert_eq!(code(new("https://me:pass@a.example.com", None)), Some("password_in_address"));
        let never = NewConnection { sure_enough: Some(0.4), ..new("http://localhost", None) };
        assert_eq!(code(never), Some("invalid_limit"));
    }
}
