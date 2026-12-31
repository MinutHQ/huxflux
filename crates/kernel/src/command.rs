//! Commands of a coding agent, such as `/review`, which a message can start with.

const SIGNING_IN: &str =
    "Signing in and out is for the whole machine. Do it there, with the agent's own program.";
const ENDING: &str = "Huxflux starts and ends the program itself.";
const EMPTYING: &str =
    "Huxflux would still show a conversation that the agent has lost. Start a new chat instead.";
const SWITCHING: &str = "The agent would go to another conversation than the one that Huxflux shows.";
const NAMING: &str = "The name would change only inside the agent. Rename the chat instead.";
const OPENING: &str = "It would let another app control the agent past Huxflux.";

/// What makes no sense in Huxflux or does harm there, whatever agent it is from.
const LEFT_OUT: &[(&str, &str)] = &[
    ("login", SIGNING_IN),
    ("logout", SIGNING_IN),
    ("quit", ENDING),
    ("exit", ENDING),
    ("clear", EMPTYING),
    ("new", EMPTYING),
    ("reset", EMPTYING),
    ("resume", SWITCHING),
    ("restore", SWITCHING),
    ("name", NAMING),
    ("rename", NAMING),
    ("remote-control", OPENING),
];

/// Why this command is never offered or run, if it is one of those.
pub fn why_left_out(command: &str) -> Option<&'static str> {
    let first = command.split_whitespace().next()?;
    LEFT_OUT.iter().find(|(name, _)| name.eq_ignore_ascii_case(first)).map(|(_, why)| *why)
}

/// What could be the name of a command at the start of this text. It can also be a path.
pub fn command_word(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix('/')?;
    rest.split(char::is_whitespace).next().filter(|word| !word.is_empty())
}

/// Whether this text runs the command with that name. Names can have several words, such as `memory show`.
pub fn runs_command(text: &str, name: &str) -> bool {
    let Some(rest) = text.trim_start().strip_prefix('/') else { return false };
    rest.strip_prefix(name).is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_has_its_name_right_after_the_slash() {
        for text in ["/review", " \n/review", "/review the diff", "/review\nall"] {
            assert!(runs_command(text, "review"), "{text:?}");
            assert_eq!(command_word(text), Some("review"), "{text:?}");
        }
        for text in ["/reviews", "/review/x", "/Review", "/ review", "review", "see /review", "//review"] {
            assert!(!runs_command(text, "review"), "{text:?}");
        }
        assert!(runs_command("/memory show all", "memory show"));
        assert!(!runs_command("/memory shows", "memory show"));
        assert!(runs_command("/$pdf x", "$pdf"));
        assert_eq!((command_word("/"), command_word("/ x"), command_word("x")), (None, None, None));
        assert_eq!(command_word("/home/me is full"), Some("home/me"));
    }

    #[test]
    fn what_does_harm_is_left_out_in_any_spelling() {
        assert!(
            ["logout", "Logout", "restore list", "clear"].iter().all(|name| why_left_out(name).is_some())
        );
        assert!(["review", "newer", "clear-cache", ""].iter().all(|name| why_left_out(name).is_none()));
    }
}
