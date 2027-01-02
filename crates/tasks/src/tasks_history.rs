//! What changed about a task, and how to put it back. Pure.

use huxflux_kernel::{Error, Result};
use serde_json::{Map, Value};

use crate::tasks_model::Fields;

/// Follows from the others, so it never keeps them from being put back.
const CHOICE: &str = "choice";

/// The user can undo changes to these. For the others there are commands, such as reopening.
const CONTENT: [&str; 7] = ["title", "text", "link", "repository", CHOICE, "depends_on", "gates"];

/// Only what differs, as it was and as it is.
pub(crate) fn difference(
    before: &Fields,
    after: &Fields,
) -> Result<(Map<String, Value>, Map<String, Value>)> {
    let (mut before, mut after) = (as_map(before)?, as_map(after)?);
    before.retain(|name, value| after.get(name) != Some(value));
    after.retain(|name, _| before.contains_key(name));
    Ok((before, after))
}

pub(crate) fn can_undo(before: &Map<String, Value>) -> bool {
    !before.is_empty() && before.keys().all(|name| CONTENT.contains(&name.as_str()))
}

/// Puts the old values back, unless they were changed again since.
pub(crate) fn undone(now: &Fields, before: Map<String, Value>, after: &Map<String, Value>) -> Result<Fields> {
    let mut fields = as_map(now)?;
    if after.iter().any(|(name, value)| name != CHOICE && fields.get(name) != Some(value)) {
        return Err(Error::conflict("changed_since", "This was changed again since then."));
    }
    fields.extend(before);
    Ok(serde_json::from_value(Value::Object(fields))?)
}

fn as_map(fields: &Fields) -> Result<Map<String, Value>> {
    match serde_json::to_value(fields)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::tasks_state::Stage;

    fn fields(title: &str, text: &str) -> Fields {
        Fields {
            title: title.into(),
            text: text.into(),
            link: None,
            repository: None,
            choice: None,
            depends_on: BTreeSet::new(),
            gates: Vec::new(),
            stage: Stage::Open,
            worker: None,
            blocked: None,
        }
    }

    #[test]
    fn undoing_restores_one_change_and_keeps_later_ones() {
        let (first, second, third) = (fields("a", "x"), fields("b", "x"), fields("b", "y"));
        let (before, after) = difference(&first, &second).unwrap();
        assert_eq!((before.len(), after.get("title")), (1, Some(&Value::from("b"))));
        assert_eq!(undone(&third, before.clone(), &after).unwrap(), fields("a", "y"));
        let again = undone(&fields("c", "x"), before, &after);
        assert_eq!(again.unwrap_err().code(), "changed_since");
    }

    #[test]
    fn only_content_can_be_undone() {
        let (first, renamed) = (fields("a", ""), fields("b", ""));
        let moved = Fields { stage: Stage::Closed, ..fields("b", "") };
        assert!(can_undo(&difference(&first, &renamed).unwrap().0));
        assert!(!can_undo(&difference(&first, &moved).unwrap().0));
        assert!(!can_undo(&Map::new()), "the creation");
    }
}
