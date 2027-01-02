//! Each name in the description of the API has one meaning.
//!
//! If two types have the same name there, one silently replaces the other, and apps read the wrong fields.

use std::{collections::BTreeMap, path::Path};

use crate::sources::visit;

pub(crate) fn check(root: &Path) -> anyhow::Result<Vec<String>> {
    let mut files = Vec::new();
    visit(&root.join("crates"), &mut |path| {
        let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        if !shown.contains("/tests/") && !shown.starts_with("crates/xtask/") {
            files.push((shown, std::fs::read_to_string(path)?));
        }
        Ok(())
    })?;
    Ok(twins(&files).into_iter().chain(unknown_events(&files)).collect())
}

/// Where the hub lists the events of all features.
const EVENTS: &str = "crates/hub/src/hub_described.rs";

/// An app can't know of events whose type isn't in the description.
fn unknown_events(files: &[(String, String)]) -> Vec<String> {
    let all = files.iter().find(|(path, _)| path == EVENTS).map_or("", |(_, text)| text);
    let mut problems = Vec::new();
    for (path, text) in files {
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        let is_made_up = ["crates/store/", "crates/testkit/"].iter().any(|one| path.starts_with(one));
        if text.contains("NewEvent { ") && !is_made_up {
            problems.push(format!("{path}: make events with `NewEvent::new`, so that they are described"));
        }
        for name in text.lines().filter_map(|line| line.strip_prefix("impl Happened for ")).map(first_word) {
            if !all.contains(&format!("add_events::<{name}>")) {
                problems.push(format!("{path}: add `{name}` to {EVENTS}"));
            }
        }
    }
    problems
}

fn twins(files: &[(String, String)]) -> Vec<String> {
    let mut places: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (path, text) in files {
        for name in described(text) {
            places.entry(name).or_default().push(path);
        }
    }
    let twins = places.into_iter().filter(|(_, places)| places.len() > 1);
    let problem = |(name, places): (String, Vec<&str>)| {
        format!(
            "{}: the API calls each of these types `{name}`. Use `#[schema(as = OtherName)]`",
            places.join(", ")
        )
    };
    twins.map(problem).collect()
}

/// The names of types with a schema, as the description has them.
fn described(text: &str) -> Vec<String> {
    let (mut names, mut attributes) = (Vec::new(), String::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with("#[") || (!attributes.is_empty() && !attributes.ends_with(']')) {
            attributes.push_str(line);
            continue;
        }
        if line.starts_with("//") {
            continue;
        }
        if attributes.contains("ToSchema")
            && let Some(name) = name_of_type(line)
        {
            let renamed = attributes.split_once("schema(as = ").map(|(_, rest)| first_word(rest));
            names.push(renamed.unwrap_or(name).to_owned());
        }
        attributes.clear();
    }
    names
}

fn name_of_type(line: &str) -> Option<&str> {
    let mut words = line.split(' ').skip_while(|word| !["struct", "enum"].contains(word));
    words.next()?;
    words.next().map(first_word)
}

fn first_word(text: &str) -> &str {
    text.split(|letter: char| !letter.is_alphanumeric() && letter != '_').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "/// A.\n#[derive(Debug, ToSchema)]\npub struct Reading {\n}\n";

    fn found(other: &str) -> usize {
        twins(&[("a.rs".into(), ONE.into()), ("b.rs".into(), other.into())]).len()
    }

    #[test]
    fn two_types_with_one_name_are_found() {
        assert_eq!(found(ONE), 1);
        assert_eq!(found("#[derive(\n    ToSchema,\n)]\n#[serde(untagged)]\nenum Reading {"), 1);
        assert_eq!(found("#[derive(ToSchema)]\n#[schema(as = Reading)]\nstruct Other;"), 1);
    }

    #[test]
    fn events_without_a_description_are_found() {
        let found = |all: &str, text: &str| {
            unknown_events(&[(EVENTS.into(), all.into()), ("a.rs".into(), text.into())]).len()
        };
        assert_eq!(found("", "impl Happened for TaskEvent {}"), 1);
        assert_eq!(found("events.add_events::<TaskEvent>();", "impl Happened for TaskEvent {}"), 0);
        assert_eq!(found("", "tx.publish(NewEvent { topic })"), 1);
        assert_eq!(found("", "#[cfg(test)]\nmod tests { NewEvent { topic } }"), 0);
    }

    #[test]
    fn types_with_other_names_or_without_a_schema_are_fine() {
        assert_eq!(found("#[derive(ToSchema)]\n#[schema(as = Other)]\nstruct Reading;"), 0);
        assert_eq!(found("#[derive(Debug)]\nstruct Reading;"), 0);
        assert_eq!(found("#[derive(ToSchema)]\nstruct Other;\nstruct Reading;"), 0);
    }
}
