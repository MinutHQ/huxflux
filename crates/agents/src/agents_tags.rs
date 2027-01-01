//! Who a message is for. Pure.

use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, ConnectionId, EntryId, Error, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{Author, BotAuthor, Tag};

/// Between a bot and the worker, without the user or finished work.
pub(crate) const MOST_TALK: u32 = 10;
const MOST_LETTERS_SHOWN: usize = 300;

/// Something that the user or the worker wrote to the bot that began their chat, and that waits for its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToBot {
    pub question: RequestId,
    pub entry: EntryId,
    pub bot: ConnectionId,
    pub agent: AgentId,
    /// The worker tagged it, and not the user.
    pub by_worker: bool,
}

/// Someone tagged the user, who hasn't reacted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub entry: EntryId,
    pub agent: AgentId,
    /// A bot. Missing if it was the worker.
    pub author: Option<Author>,
    /// Whether an answer can be sent to that bot.
    pub can_answer: bool,
    pub text: String,
}

/// A bot and a worker wrote each other too much, so this message waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldTalk {
    pub entry: EntryId,
    pub agent: AgentId,
    pub bot: BotAuthor,
}

/// Without a tag, a message is for the worker.
pub(crate) fn is_for_worker(tags: &[Tag]) -> bool {
    tags.is_empty() || tags.contains(&Tag::Worker {})
}

pub(crate) fn bots_in(tags: &[Tag]) -> impl Iterator<Item = ConnectionId> {
    tags.iter().filter_map(|tag| match tag {
        Tag::Bot { bot } => Some(*bot),
        Tag::Worker {} | Tag::User {} => None,
    })
}

/// Each tag once. Bots can't tag other bots, or two of them could go on without anybody here.
pub(crate) fn checked(caller: Caller, tags: &[Tag]) -> Result<Vec<Tag>> {
    let all: BTreeSet<Tag> = tags.iter().copied().collect();
    let tags: Vec<Tag> = all.into_iter().collect();
    match caller {
        Caller::User if tags == [Tag::User {}] => {
            Err(Error::invalid("nobody_tagged", "You have tagged only yourself."))
        }
        Caller::User => Ok(tags.into_iter().filter(|tag| *tag != Tag::User {}).collect()),
        Caller::Outside(_) if bots_in(&tags).next().is_some() => {
            Err(Error::denied("bots_not_for_you", "You can tag the worker and the user, but no other bot."))
        }
        Caller::Agent(_) if !tags.is_empty() => {
            Err(Error::denied("no_tags", "A message to another agent goes only to that agent."))
        }
        Caller::Outside(_) | Caller::Agent(_) => Ok(tags),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Tagged {
    pub(crate) user: bool,
    pub(crate) bot: bool,
}

/// What a bot writes goes to the worker. `@user` in it shows it to the user too.
pub fn tags_of_bot(text: &str) -> Vec<Tag> {
    if tagged_in(text, None).user { vec![Tag::Worker {}, Tag::User {}] } else { Vec::new() }
}

/// Who is tagged in the words of a worker or a bot, such as `@Helper` or `@you`. Code and quotes don't count.
pub(crate) fn tagged_in(text: &str, bot: Option<&str>) -> Tagged {
    let bot = bot.map(str::to_lowercase);
    // No bot is called "you" or "user", but a name can begin like that.
    let names = bot.iter().map(|name| (name.as_str(), true)).chain([("you", false), ("user", false)]);
    let mut found = Tagged::default();
    let mut is_code = false;
    for line in text.lines() {
        let line = line.trim_start().to_lowercase();
        if line.starts_with("```") {
            is_code = !is_code;
        }
        if is_code || line.starts_with('>') {
            continue;
        }
        for words in line.split('`').step_by(2) {
            for (at, _) in words.match_indices('@') {
                let (before, after) =
                    (words.get(..at).unwrap_or_default(), words.get(at + 1..).unwrap_or_default());
                let is_part = |last: char| last.is_alphanumeric() || "._-/@".contains(last);
                if before.chars().next_back().is_some_and(is_part) {
                    continue;
                }
                let is_here = |name: &str| {
                    after.strip_prefix(name).is_some_and(|rest| {
                        !rest.starts_with(|next: char| next.is_alphanumeric() || next == '_')
                    })
                };
                match names.clone().find(|(name, _)| is_here(name)) {
                    Some((_, true)) => found.bot = true,
                    Some((_, false)) => found.user = true,
                    None => {}
                }
            }
        }
    }
    found
}

/// The start of a text, for a list.
pub(crate) fn start_of(text: &str) -> String {
    let mut letters = text.chars();
    let start: String = letters.by_ref().take(MOST_LETTERS_SHOWN).collect();
    if letters.next().is_some() { format!("{start}…") } else { start }
}

#[cfg(test)]
mod tests {
    use huxflux_policy::Subject;

    use super::*;

    const WORKER: Tag = Tag::Worker {};
    const USER: Tag = Tag::User {};

    #[test]
    fn only_the_user_tags_bots() {
        let bot = Tag::Bot { bot: ConnectionId::generate() };
        let outside = Caller::Outside(ConnectionId::generate());
        let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
        for (caller, tags, expected) in [
            (Caller::User, vec![bot, WORKER, bot], Ok(vec![WORKER, bot])),
            (Caller::User, vec![USER, bot], Ok(vec![bot])),
            (Caller::User, vec![USER], Err("nobody_tagged")),
            (outside, vec![USER, WORKER], Ok(vec![WORKER, USER])),
            (outside, vec![bot], Err("bots_not_for_you")),
            (agent, vec![], Ok(vec![])),
            (agent, vec![USER], Err("no_tags")),
        ] {
            assert_eq!(checked(caller, &tags).map_err(|error| error.code()), expected, "{tags:?}");
        }
    }

    #[test]
    fn a_worker_tags_by_name_outside_of_code() {
        for (name, text, user, bot) in [
            ("Helper", "@helper: which one?", false, true),
            ("Helper Two", "Ask @Helper two, please", false, true),
            ("Helper", "(@Helper) and @you.", true, true),
            ("Helper", "@helpers @youth me@you.com a/@helper", false, false),
            ("Helper", "Use `@Helper` or\n```\n@you\n```\n> @Helper", false, false),
            ("Helper", "İ @HELPER", false, true),
            ("User Two", "@user two", false, true),
        ] {
            assert_eq!(tagged_in(text, Some(name)), Tagged { user, bot }, "{text}");
        }
        assert_eq!(tagged_in("@Helper", None), Tagged::default());
    }

    #[test]
    fn a_bot_writes_to_the_worker_and_can_show_it_to_the_user() {
        assert_eq!(tags_of_bot("Is that fine?"), []);
        assert_eq!(tags_of_bot("Is that fine, @user?"), [WORKER, USER]);
    }
}
