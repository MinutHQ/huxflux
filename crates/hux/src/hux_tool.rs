//! Turns a tool's definition into a command: its help, and its options into the JSON that the tool takes.

use std::{collections::VecDeque, fmt::Write, io::Read};

use serde_json::{Map, Value};

pub(crate) struct Tool {
    pub(crate) name: String,
    description: String,
    options: Map<String, Value>,
    required: Vec<String>,
    /// The option that takes everything after the name, for a tool with commands of its own.
    pub(crate) words: Option<String>,
}

/// `start_project` can also be written as `start-project`.
fn plain(name: &str) -> String {
    name.replace('-', "_")
}

fn text_of(value: &Value, field: &str) -> String {
    value.get(field).and_then(Value::as_str).unwrap_or_default().to_owned()
}

impl Tool {
    pub(crate) fn from_listed(mut listed: Value) -> Option<Self> {
        let name = listed.get("name")?.as_str()?.to_owned();
        let required = listed.pointer("/inputSchema/required").and_then(Value::as_array);
        let required = required.into_iter().flatten().filter_map(Value::as_str).map(Into::into).collect();
        let options = match listed.pointer_mut("/inputSchema/properties").map(Value::take) {
            Some(Value::Object(options)) => options,
            _ => Map::new(),
        };
        let words = listed.pointer("/_meta/huxflux~1words").and_then(Value::as_str).map(Into::into);
        Some(Self { name, description: text_of(&listed, "description"), options, required, words })
    }

    pub(crate) fn is_called(&self, name: &str) -> bool {
        plain(&self.name) == plain(name)
    }

    pub(crate) fn takes(&self, option: &str) -> bool {
        self.option(option).is_some()
    }

    fn option(&self, name: &str) -> Option<(&String, &Value)> {
        self.options.iter().find(|(known, _)| plain(known) == plain(name))
    }

    pub(crate) fn help(&self) -> String {
        let mut help = format!("{}\n", self.description);
        for (name, schema) in &self.options {
            let kind = kinds(schema).join("|");
            write!(help, "\n  --{name}").ok();
            if kind != "boolean" {
                write!(help, " <{}>", if kind.is_empty() { "value" } else { &kind }).ok();
            }
            if self.required.contains(name) {
                help += " (required)";
            }
            let description = text_of(schema, "description");
            if !description.is_empty() {
                write!(help, "  {description}").ok();
            }
            if let Some(Value::Array(choices)) = schema.get("enum") {
                let choices: Vec<_> = choices.iter().map(shown).collect();
                write!(help, " One of: {}.", choices.join(", ")).ok();
            }
        }
        help
    }

    /// The options, or all of them as one JSON object.
    pub(crate) fn read(&self, arguments: Vec<String>, input: &mut dyn Read) -> Result<Value, String> {
        let mut arguments = VecDeque::from(arguments);
        if arguments.len() == 1
            && let Some(Ok(all @ Value::Object(_))) = arguments.front().map(|text| serde_json::from_str(text))
        {
            return Ok(all);
        }
        let mut content = Map::new();
        while let Some(argument) = arguments.pop_front() {
            let Some(option) = argument.strip_prefix("--") else {
                return Err(format!("{argument:?} belongs to no option."));
            };
            let (option, given) = match option.split_once('=') {
                Some((option, value)) => (option, Some(value.to_owned())),
                None => (option, None),
            };
            let (name, schema) = self
                .option(option)
                .ok_or_else(|| format!("There is no option --{option}.{}", self.names_of_options()))?;
            let text = match given {
                Some(text) => text,
                None if kinds(schema) == ["boolean"] => match arguments.front() {
                    Some(next) if next == "true" || next == "false" => {
                        arguments.pop_front().unwrap_or_default()
                    }
                    _ => "true".into(),
                },
                None => arguments.pop_front().ok_or_else(|| format!("--{name} needs a value."))?,
            };
            let text = if text == "-" { all_of(input)? } else { text };
            put(&mut content, name, schema, text)?;
        }
        match self.required.iter().find(|name| !content.contains_key(*name)) {
            Some(missing) => Err(format!("--{missing} is missing.")),
            None => Ok(Value::Object(content)),
        }
    }

    fn names_of_options(&self) -> String {
        if self.options.is_empty() {
            return " It has none.".into();
        }
        let names: Vec<_> = self.options.keys().map(|name| format!("--{name}")).collect();
        format!(" It has {}.", names.join(", "))
    }
}

pub(crate) fn list(tools: &[Tool]) -> String {
    let mut text = "Tools of Huxflux. `hux <tool> --help` shows the options of one.\n".to_owned();
    for tool in tools {
        write!(text, "\n  {}  {}", tool.name, tool.description).ok();
    }
    text + "\n\nA value of `-` is read from the standard input. `--json` prints the answer as JSON."
}

fn all_of(input: &mut dyn Read) -> Result<String, String> {
    let mut text = String::new();
    input.read_to_string(&mut text).map_err(|error| format!("The standard input can't be read: {error}."))?;
    Ok(text)
}

fn shown(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), ToOwned::to_owned)
}

/// Without `null`, which is what leaving the option out means.
fn kinds(schema: &Value) -> Vec<&str> {
    let kinds = match schema.get("type") {
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(kind)) => vec![kind.as_str()],
        _ => Vec::new(),
    };
    kinds.into_iter().filter(|kind| *kind != "null").collect()
}

/// An option for a list can be given more than once, or hold the list as JSON.
fn put(content: &mut Map<String, Value>, name: &str, schema: &Value, text: String) -> Result<(), String> {
    let wrong = |problem: String| format!("--{name} {problem}");
    if kinds(schema) != ["array"] {
        let value = value(schema, text).map_err(wrong)?;
        return match content.insert(name.into(), value) {
            Some(_) => Err(wrong("was given twice.".into())),
            None => Ok(()),
        };
    }
    let mut new = match serde_json::from_str(&text) {
        Ok(Value::Array(items)) => items,
        _ => vec![value(schema.get("items").unwrap_or(&Value::Null), text).map_err(wrong)?],
    };
    if let Value::Array(items) = content.entry(name).or_insert_with(|| Value::Array(Vec::new())) {
        items.append(&mut new);
    }
    Ok(())
}

fn value(schema: &Value, text: String) -> Result<Value, String> {
    let kinds = kinds(schema);
    let read: Option<Value> = serde_json::from_str(&text).ok();
    let fits = |value: &Value| {
        kinds.iter().any(|kind| match *kind {
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            _ => false,
        })
    };
    match read {
        Some(value) if fits(&value) => Ok(value),
        // The definition doesn't say, so this is a guess. The hub checks it.
        Some(value) if kinds.is_empty() && !value.is_string() => Ok(value),
        _ if kinds.is_empty() || kinds.contains(&"string") => Ok(Value::String(text)),
        _ => Err(format!("must be of type {}.", kinds.join(" or "))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool() -> Tool {
        Tool::from_listed(json!({
            "name": "save_task",
            "description": "Saves a task.",
            "inputSchema": { "type": "object", "required": ["title"], "properties": {
                "title": { "type": "string", "description": "What to do." },
                "state": { "type": ["string", "null"], "enum": ["open", "done"] },
                "rank": { "type": "integer" },
                "is_urgent": { "type": "boolean" },
                "labels": { "type": "array", "items": { "type": "string" } },
                "sizes": { "type": "array", "items": { "type": "integer" } },
                "extra": { "type": "object" },
                "any": {},
            } },
        }))
        .unwrap()
    }

    fn read(arguments: &[&str]) -> Result<Value, String> {
        let arguments = arguments.iter().map(ToString::to_string).collect();
        tool().read(arguments, &mut "from\nthe input".as_bytes())
    }

    #[test]
    fn options_become_the_json_that_the_tool_takes() {
        for (arguments, expected) in [
            (vec!["--title", "a"], json!({ "title": "a" })),
            (vec!["--title=a=b"], json!({ "title": "a=b" })),
            (vec!["--title", "12"], json!({ "title": "12" })),
            (vec!["--title", "--rank"], json!({ "title": "--rank" })),
            (vec!["--title", "-"], json!({ "title": "from\nthe input" })),
            (
                vec!["--is-urgent", "--title", "a", "--rank", "-2"],
                json!({ "title": "a", "rank": -2, "is_urgent": true }),
            ),
            (vec!["--is_urgent", "false", "--title", "a"], json!({ "title": "a", "is_urgent": false })),
            (
                vec!["--labels", "x", "--labels", "7", "--title", "a"],
                json!({ "title": "a", "labels": ["x", "7"] }),
            ),
            (vec!["--title", "a", "--labels", r#"["x","y"]"#], json!({ "title": "a", "labels": ["x", "y"] })),
            (vec!["--title", "a", "--sizes", "3"], json!({ "title": "a", "sizes": [3] })),
            (vec!["--title", "a", "--extra", r#"{"b":1}"#], json!({ "title": "a", "extra": { "b": 1 } })),
            (vec!["--title", "a", "--any", "3"], json!({ "title": "a", "any": 3 })),
            (vec!["--title", "a", "--any", "x"], json!({ "title": "a", "any": "x" })),
            (vec![r#"{"title":"a","rank":1}"#], json!({ "title": "a", "rank": 1 })),
        ] {
            assert_eq!(read(&arguments), Ok(expected), "{arguments:?}");
        }
    }

    #[test]
    fn a_mistake_is_explained() {
        for (arguments, expected) in [
            (vec![], "--title is missing."),
            (vec!["--title"], "--title needs a value."),
            (vec!["a"], "\"a\" belongs to no option."),
            (vec!["--title", "a", "--title", "b"], "--title was given twice."),
            (vec!["--title", "a", "--rank", "high"], "--rank must be of type integer."),
            (vec!["--title", "a", "--rank", "1.5"], "--rank must be of type integer."),
            (vec!["--title", "a", "--sizes", "x"], "--sizes must be of type integer."),
            (vec!["--is_urgent=maybe"], "--is_urgent must be of type boolean."),
        ] {
            assert_eq!(read(&arguments), Err(expected.into()), "{arguments:?}");
        }
        let unknown = read(&["--name", "a"]).unwrap_err();
        assert!(unknown.starts_with("There is no option --name. It has --"), "{unknown}");
    }

    #[test]
    fn help_comes_from_the_definition() {
        let help = tool().help();
        assert!(help.starts_with("Saves a task.\n"), "{help}");
        for line in [
            "  --title <string> (required)  What to do.",
            "  --state <string> One of: open, done.",
            "  --is_urgent",
        ] {
            assert!(help.lines().any(|known| known == line), "{line}\n{help}");
        }
        assert!(list(&[tool()]).contains("\n  save_task  Saves a task.\n"));
        assert!(tool().is_called("save-task") && !tool().is_called("save"));
    }
}
