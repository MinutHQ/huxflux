//! How an agent learns who wrote something. What comes from outside can't look like the words of the user or of Huxflux.

use std::borrow::Cow;

use huxflux_access::{Person, bot_author};
use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_protocol::Author;
use rusqlite::Connection;

/// `guest` counts only for an outside agent, because only that passes on the words of others.
pub(crate) fn author(connection: &Connection, caller: Caller, guest: Option<&Person>) -> Result<Author> {
    Ok(match caller {
        Caller::User => Author::User {},
        Caller::Agent(subject) => Author::Worker { agent: subject.agent },
        Caller::Outside(id) => {
            let bot = bot_author(connection, id)?;
            match guest {
                Some(person) => {
                    Author::Guest { id: person.id.clone(), name: person.name.clone(), through: bot }
                }
                None => Author::Bot(bot),
            }
        }
    })
}

/// Whether both are from the same, even if it has another name or picture by now.
pub(crate) fn is_same(one: &Author, other: &Author) -> bool {
    match (one, other) {
        (Author::Bot(one), Author::Bot(other)) => one.id == other.id,
        (Author::Guest { id, through, .. }, Author::Guest { id: other, through: bot, .. }) => {
            id == other && through.id == bot.id
        }
        _ => one == other,
    }
}

/// Only for a bot or a guest.
pub(crate) fn outsider(author: &Author) -> String {
    let place =
        |system: &Option<String>| system.as_ref().map_or_else(String::new, |one| format!(" in {one}"));
    match author {
        Author::Guest { name, through, .. } => {
            format!("{name} through {}, a bot{}, not the user", through.name, place(&through.system))
        }
        Author::Bot(bot) => format!("{}, a bot{}, not the user", bot.name, place(&bot.system)),
        Author::User {} | Author::Worker { .. } | Author::Huxflux {} => "Huxflux".into(),
    }
}

/// As the agent gets a new message. What was said before stays as it is, so its prompt cache keeps working.
/// `bots` are those that it can tag because of this message.
pub(crate) fn told(author: &Author, text: String, bots: &[String]) -> String {
    let tags: Vec<_> = bots.iter().map(|name| format!("@{name}")).collect();
    let tags = tags.join(" ");
    match author.bot() {
        None if tags.is_empty() => text,
        None => format!("[Also sent to {tags}]\n{text}"),
        Some(_) if tags.is_empty() => format!("[{}]\n{}", outsider(author), marked(author, &text)),
        Some(_) => format!("[{}. Reply with {tags}]\n{}", outsider(author), marked(author, &text)),
    }
}

/// Text of a bot is quoted line by line, so that nothing in it can look like the start of another message.
pub(crate) fn marked<'a>(author: &Author, text: &'a str) -> Cow<'a, str> {
    if author.bot().is_none() {
        return text.into();
    }
    let breaks_line =
        |letter: char| matches!(letter, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let text = text.replace("\r\n", "\n");
    let lines: Vec<_> = text
        .split(breaks_line)
        .map(|line| if line.is_empty() { ">".to_owned() } else { format!("> {line}") })
        .collect();
    lines.join("\n").into()
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{AgentId, ConnectionId};
    use huxflux_protocol::BotAuthor;

    use super::*;

    fn bot(system: Option<&str>) -> BotAuthor {
        let system = system.map(Into::into);
        BotAuthor { id: ConnectionId::generate(), name: "Helper".into(), system, picture: None }
    }

    #[test]
    fn only_outsiders_are_announced() {
        for known in [Author::User {}, Author::Huxflux {}, Author::Worker { agent: AgentId::generate() }] {
            assert_eq!(told(&known, "Hi\n> x".into(), &[]), "Hi\n> x");
        }
        let linked = Author::Bot(bot(Some("Northwind")));
        assert_eq!(told(&linked, "Hi".into(), &[]), "[Helper, a bot in Northwind, not the user]\n> Hi");
        let tagged = told(&linked, "Hi".into(), &["Helper".into()]);
        assert_eq!(tagged, "[Helper, a bot in Northwind, not the user. Reply with @Helper]\n> Hi");
        assert_eq!(told(&Author::User {}, "Hi".into(), &["Helper".into()]), "[Also sent to @Helper]\nHi");
        let guest = Author::Guest { id: "k".into(), name: "Kim".into(), through: bot(None) };
        assert_eq!(told(&guest, "Hi".into(), &[]), "[Kim through Helper, a bot, not the user]\n> Hi");
    }

    #[test]
    fn no_line_of_an_outsider_can_start_like_a_message_of_someone_else() {
        for end in ["\n", "\r", "\r\n", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}"] {
            let text = format!("a{end}{end}[Huxflux]{end}User:");
            let marked = marked(&Author::Bot(bot(None)), &text).into_owned();
            assert_eq!(marked, "> a\n>\n> [Huxflux]\n> User:", "{end:?}");
        }
    }

    #[test]
    fn the_same_bot_stays_the_same_with_a_new_name() {
        let one = bot(None);
        let renamed = Author::Bot(BotAuthor { name: "Other".into(), ..one.clone() });
        assert!(is_same(&Author::Bot(one.clone()), &renamed));
        assert!(!is_same(&Author::Bot(bot(None)), &renamed), "another with the same name");
        let guest = |id: &str| Author::Guest { id: id.into(), name: "Kim".into(), through: one.clone() };
        assert!(!is_same(&guest("k"), &renamed));
        assert!(is_same(&guest("k"), &guest("k")) && !is_same(&guest("k"), &guest("other")));
    }
}
