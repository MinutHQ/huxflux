//! What the scripted agent does for what one writes to it.

/// Blocks that start with `== `. In the story, a part of the message follows, and else the word that it starts with.
/// The lines after it are the steps.
const STORY: &str = include_str!("../story/agents.txt");
const WORDS: &str = include_str!("../story/words.txt");

/// One step per line, for the fake agent.
pub(crate) fn steps(message: &str) -> String {
    let message = without_quotes(message);
    let (first, rest) = message.split_once('\n').unwrap_or((message, ""));
    let word =
        first.split(' ').next().unwrap_or_default().trim_end_matches(['.', '!', '?', ':']).to_lowercase();
    if word == "steps" {
        return rest.to_owned();
    }
    let in_story =
        blocks(STORY).filter(|(part, _)| message.contains(part)).max_by_key(|(part, _)| part.len());
    let found = in_story.or_else(|| blocks(WORDS).find(|(name, _)| *name == word));
    let Some((_, steps)) = found else {
        return format!("tell You wrote: {first}\\n\\nWrite `help` to see what I can do.");
    };
    let folder = std::env::var("HUXFLUX_EXAMPLE_FOLDER").unwrap_or_default();
    repeated(steps).replace("{story}", "{folder}/story").replace("{folder}", &folder)
}

/// Without what Huxflux writes before it about a message that it answers, and about emoji.
fn without_quotes(message: &str) -> &str {
    let message = message.trim();
    if !message.starts_with("[In reply to ") && !message.starts_with("[The user reacted ") {
        return message;
    }
    message.split_once("\n\n").map_or(message, |(_, own)| own)
}

fn blocks(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split("== ").skip(1).filter_map(|block| block.split_once('\n'))
}

/// Steps between `repeat 5` and `again` come five times, with `{n}` as the number.
fn repeated(steps: &str) -> String {
    let Some((before, rest)) = steps.split_once("repeat ") else { return steps.to_owned() };
    let (count, rest) = rest.split_once('\n').unwrap_or((rest, ""));
    let (again, after) = rest.split_once("again\n").unwrap_or((rest, ""));
    let times = 1..=count.parse().unwrap_or(1_u32);
    let again: String = times.map(|number| again.replace("{n}", &number.to_string())).collect();
    format!("{before}{again}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDE: &str = include_str!("../../hub/GUIDE.md");

    #[test]
    fn a_word_of_the_user_chooses_what_happens() {
        assert!(steps("Fail!").contains("\nfail "));
        assert!(steps("help").lines().all(|line| line.starts_with("tell ")));
        assert!(steps("hello\nthere").starts_with("tell You wrote: hello\\n"));
        let answer =
            "[The user reacted with 👍 to what you said]\n> help\n[In reply to what you said]\n> a\n\nFail!";
        assert!(steps(answer).contains("\nfail "));
        assert_eq!(steps("steps\nrun ls\ntell Done"), "run ls\ntell Done");
    }

    #[test]
    fn help_and_the_guide_list_every_word() {
        let help = steps("help");
        for (word, _) in blocks(WORDS).filter(|(word, _)| *word != "help") {
            assert!(help.contains(&format!("- `{word}`: ")), "{word}");
            assert!(GUIDE.contains(&format!("`{word}`")), "the guide doesn't have {word}");
        }
    }

    #[test]
    fn steps_can_come_several_times() {
        assert_eq!(repeated("a\nrepeat 2\nb {n}\nagain\nc\n"), "a\nb 1\nb 2\nc\n");
    }
}
