//! Reads the commands that an agent offers. They come from files of repositories too, so nothing in them is trusted.

use huxflux_kernel::why_left_out;
use huxflux_protocol::{CommandSource, OfferedCommand};
use serde_json::Value;

/// So that a list with many long descriptions stays small enough to send.
const MOST: usize = 1000;
const LONGEST_NAME: usize = 200;
const LONGEST_DESCRIPTION: usize = 1000;
const LONGEST_HINT: usize = 300;
/// How the names of skills begin in Codex and Pi.
const SKILLS: [&str; 2] = ["$", "skill:"];

/// All of them, if this update lists them.
pub(crate) fn commands(update: &Value) -> Option<Vec<OfferedCommand>> {
    if update.get("sessionUpdate")?.as_str()? != "available_commands_update" {
        return None;
    }
    let mut commands: Vec<OfferedCommand> = Vec::new();
    for listed in update.get("availableCommands")?.as_array()? {
        // One that can't be used doesn't take the others with it.
        let Some(command) = command(listed) else { continue };
        if commands.iter().all(|known| known.name != command.name) {
            commands.push(command);
        }
        if commands.len() == MOST {
            break;
        }
    }
    Some(commands)
}

fn command(listed: &Value) -> Option<OfferedCommand> {
    let name = listed.get("name")?.as_str()?;
    // Some agents list the slash too.
    let name = name.strip_prefix('/').unwrap_or(name);
    let is_usable = !name.is_empty() && name.len() <= LONGEST_NAME && name == one_line(name);
    if !is_usable || why_left_out(name).is_some() {
        return None;
    }
    let description = one_line(listed.get("description").and_then(Value::as_str).unwrap_or_default());
    let (description, source) = source_of(&description);
    let hint = listed.pointer("/input/hint").and_then(Value::as_str).map(one_line);
    Some(OfferedCommand {
        name: name.into(),
        description: cut(description, LONGEST_DESCRIPTION),
        hint: hint.filter(|hint| !hint.is_empty()).map(|hint| cut(&hint, LONGEST_HINT)),
        source,
        is_skill: SKILLS.iter().any(|begin| name.starts_with(begin)),
    })
}

/// ACP has no field for it, but some agents add it to the description.
fn source_of(description: &str) -> (&str, Option<CommandSource>) {
    let sources = [("(project)", CommandSource::Repository), ("(user)", CommandSource::User)];
    for (mark, source) in sources {
        if let Some(rest) = description.strip_suffix(mark) {
            return (rest.trim_end(), Some(source));
        }
    }
    (description, None)
}

fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn cut(text: &str, longest: usize) -> String {
    if text.chars().count() <= longest {
        return text.into();
    }
    let start: String = text.chars().take(longest - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(listed: &Value) -> Vec<OfferedCommand> {
        commands(&json!({ "sessionUpdate": "available_commands_update", "availableCommands": listed }))
            .unwrap()
    }

    fn names(listed: &Value) -> Vec<String> {
        read(listed).into_iter().map(|command| command.name).collect()
    }

    #[test]
    fn a_command_has_what_the_agent_says_about_it() {
        let listed = json!([
            { "name": "review", "description": "Reviews it (project)", "input": { "hint": "[what]" } },
            { "name": "mine", "description": "Mine (user)", "input": null },
            { "name": "/bare" },
            { "name": "compact", "description": "Makes\nroom", "input": { "hint": " " } },
        ]);
        let command = |name: &str, description: &str, hint: Option<&str>, source| OfferedCommand {
            name: name.into(),
            description: description.into(),
            hint: hint.map(Into::into),
            source,
            is_skill: false,
        };
        assert_eq!(
            read(&listed),
            [
                command("review", "Reviews it", Some("[what]"), Some(CommandSource::Repository)),
                command("mine", "Mine", None, Some(CommandSource::User)),
                command("bare", "", None, None),
                command("compact", "Makes room", None, None),
            ]
        );
    }

    #[test]
    fn odd_ones_are_skipped_and_the_rest_stays() {
        let listed = json!([
            5, {}, { "name": "" }, { "name": "/" }, { "name": "a\nb" }, { "name": " x" }, { "name": "a\u{7}" },
            { "name": "x".repeat(201) }, { "name": "logout" }, { "name": "restore list" },
            { "name": "plugin:do it" }, { "name": "写" }, { "name": "$pdf" }, { "name": "写" },
        ]);
        assert_eq!(names(&listed), ["plugin:do it", "写", "$pdf"]);
        assert_eq!(read(&listed).iter().map(|one| one.is_skill).collect::<Vec<_>>(), [false, false, true]);
        assert_eq!(names(&json!([])), [""; 0]);
        for wrong in [json!({}), json!({ "sessionUpdate": "available_commands_update" }), json!("x")] {
            assert!(commands(&wrong).is_none());
        }
    }

    #[test]
    fn a_long_list_stays_small() {
        let one = |number| json!({ "name": format!("c{number}"), "description": "é".repeat(5000) });
        let commands = read(&(0..1200).map(one).collect());
        assert_eq!(commands.len(), MOST);
        let first = commands.first().unwrap();
        assert_eq!(first.description.chars().count(), LONGEST_DESCRIPTION);
        assert!(first.description.ends_with("é…"));
    }
}
