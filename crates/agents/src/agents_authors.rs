//! How an agent learns who wrote something. What comes from outside can't look like the words of the user or of Huxflux.

use std::borrow::Cow;

use huxflux_access::bot_author;
use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_protocol::Author;
use rusqlite::Connection;

pub(crate) fn author(connection: &Connection, caller: Caller) -> Result<Author> {
    Ok(match caller {
        Caller::User => Author::User {},
        Caller::Agent(subject) => Author::Worker { agent: subject.agent },
        Caller::Outside(id) => Author::Bot(bot_author(connection, id)?),
    })
}

/// Whether both are from the same, even if it has another name or picture by now.
pub(crate) fn is_same(one: &Author, other: &Author) -> bool {
    match (one, other) {
        (Author::Bot(one), Author::Bot(other)) => one.id == other.id,
        _ => one == other,
    }
}

/// Only for a bot.
pub(crate) fn outsider(author: &Author) -> String {
    author.bot().map_or_else(|| "Huxflux".into(), |bot| format!("{}, a bot, not the user", bot.name))
}

/// As the agent gets a new message. What was said before stays as it is, so its prompt cache keeps working.
/// `also_to` is a bot that it can tag because of this message.
pub(crate) fn told(author: &Author, text: String, also_to: Option<&str>) -> String {
    match (author.bot(), also_to) {
        (Some(_), _) => format!("[{}]\n{}", outsider(author), marked(author, &text)),
        (None, Some(name)) => format!("[Also sent to @{name}]\n{text}"),
        (None, None) => text,
    }
}

/// Text of a bot is quoted line by line, so that nothing in it can look like the start of another message.
pub(crate) fn marked<'a>(author: &Author, text: &'a str) -> Cow<'a, str> {
    if author.bot().is_some() { in_lines(text).into() } else { text.into() }
}

pub(crate) fn in_lines(text: &str) -> String {
    let breaks_line =
        |letter: char| matches!(letter, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let text = text.replace("\r\n", "\n");
    let lines: Vec<_> = text
        .split(breaks_line)
        .map(|line| if line.is_empty() { ">".to_owned() } else { format!("> {line}") })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{AgentId, ConnectionId};
    use huxflux_protocol::BotAuthor;

    use super::*;

    fn bot() -> BotAuthor {
        BotAuthor { id: ConnectionId::generate(), name: "Helper".into(), picture: None }
    }

    #[test]
    fn only_outsiders_are_announced() {
        for known in [Author::User {}, Author::Huxflux {}, Author::Worker { agent: AgentId::generate() }] {
            assert_eq!(told(&known, "Hi\n> x".into(), None), "Hi\n> x");
        }
        assert_eq!(told(&Author::Bot(bot()), "Hi".into(), None), "[Helper, a bot, not the user]\n> Hi");
        assert_eq!(told(&Author::User {}, "Hi".into(), Some("Helper")), "[Also sent to @Helper]\nHi");
    }

    #[test]
    fn no_line_of_an_outsider_can_start_like_a_message_of_someone_else() {
        for end in ["\n", "\r", "\r\n", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
            let text = format!("a{end}{end}[Huxflux]{end}User:");
            let marked = marked(&Author::Bot(bot()), &text).into_owned();
            assert_eq!(marked, "> a\n>\n> [Huxflux]\n> User:", "{end:?}");
        }
    }

    #[test]
    fn the_same_bot_stays_the_same_with_a_new_name() {
        let one = bot();
        let renamed = Author::Bot(BotAuthor { name: "Other".into(), ..one.clone() });
        assert!(is_same(&Author::Bot(one), &renamed));
        assert!(!is_same(&Author::Bot(bot()), &renamed), "another with the same name");
    }
}
