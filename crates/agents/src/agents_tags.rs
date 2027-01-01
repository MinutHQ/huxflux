//! Who a message is for. Pure.

use std::collections::BTreeSet;

use huxflux_kernel::{AgentId, ConnectionId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{Author, BotAuthor, Tag};

/// Between a bot and the worker, without the user or finished work.
pub(crate) const MOST_TALK: u32 = 10;
const MOST_TAGS: usize = 10;
const MOST_LETTERS_SHOWN: usize = 300;

/// Something that the user or a worker wrote to a bot, and that waits to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToBot {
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
    /// A bot, or a guest through one. Missing if it was the worker.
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
    if all.len() > MOST_TAGS {
        return Err(Error::invalid("too_many_tags", "Tag at most 10 at once."));
    }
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

/// Who hears an answer of a bot. Without a tag, that is who asked it. The worker hears it only if `may_reach_worker`,
/// because a bot directs only work that it began itself.
pub(crate) fn audience(tags: &[Tag], by_worker: bool, may_reach_worker: bool) -> Vec<Tag> {
    let mut to: Vec<Tag> = Vec::new();
    if tags.contains(&Tag::Worker {}) && (by_worker || may_reach_worker) {
        to.push(Tag::Worker {});
    }
    if tags.contains(&Tag::User {}) {
        to.push(Tag::User {});
    }
    if to.is_empty() {
        to.push(if by_worker { Tag::Worker {} } else { Tag::User {} });
    }
    to
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Tagged {
    pub(crate) user: bool,
    pub(crate) bots: BTreeSet<ConnectionId>,
}

/// Whom a worker tags in its words, such as `@Helper` or `@you`. Code and quotes don't count. If two bots have the same
/// name, it is for the user, who can tell them apart.
pub(crate) fn tagged_in(text: &str, bots: &[(ConnectionId, String)]) -> Tagged {
    let mut names: Vec<(String, Option<ConnectionId>)> =
        bots.iter().map(|(id, name)| (name.to_lowercase(), Some(*id))).collect();
    names.extend(["you", "user"].map(|name| (name.to_owned(), None)));
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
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
                if before
                    .chars()
                    .next_back()
                    .is_some_and(|last| last.is_alphanumeric() || "._-/@".contains(last))
                {
                    continue;
                }
                let is_here = |name: &str| {
                    after.strip_prefix(name).is_some_and(|rest| {
                        !rest.starts_with(|next: char| next.is_alphanumeric() || next == '_')
                    })
                };
                let Some((name, _)) = names.iter().find(|(name, _)| is_here(name)) else { continue };
                match names.iter().filter(|(other, _)| other == name).map(|(_, id)| *id).collect::<Vec<_>>()[..]
                {
                    [Some(bot)] => {
                        found.bots.insert(bot);
                    }
                    _ => found.user = true,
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
        let many: Vec<_> = (0..11).map(|_| Tag::Bot { bot: ConnectionId::generate() }).collect();
        assert_eq!(checked(Caller::User, &many).unwrap_err().code(), "too_many_tags");
    }

    #[test]
    fn a_bot_reaches_a_worker_only_if_it_asked_or_is_its_own() {
        for (tags, by_worker, may, expected) in [
            (vec![], false, false, vec![USER]),
            (vec![], true, false, vec![WORKER]),
            (vec![WORKER], false, false, vec![USER]),
            (vec![WORKER], false, true, vec![WORKER]),
            (vec![WORKER, USER], true, false, vec![WORKER, USER]),
            (vec![USER], true, false, vec![USER]),
        ] {
            assert_eq!(audience(&tags, by_worker, may), expected, "{tags:?} {by_worker} {may}");
        }
    }

    #[test]
    fn a_worker_tags_by_name_outside_of_code() {
        let (one, two) = (ConnectionId::generate(), ConnectionId::generate());
        let bots = [(one, "Helper".to_owned()), (two, "Helper Two".to_owned())];
        let to = |user, bots: &[ConnectionId]| Tagged { user, bots: bots.iter().copied().collect() };
        for (text, expected) in [
            ("@helper: which one?", to(false, &[one])),
            ("Ask @Helper two, please", to(false, &[two])),
            ("(@Helper) and @you.", to(true, &[one])),
            ("@helpers @youth me@you.com a/@helper", to(false, &[])),
            ("Use `@Helper` or\n```\n@you\n```\n> @Helper", to(false, &[])),
            ("İ @HELPER", to(false, &[one])),
        ] {
            assert_eq!(tagged_in(text, &bots), expected, "{text}");
        }
        let same = [(one, "Helper".to_owned()), (two, "helper".to_owned())];
        assert_eq!(tagged_in("@Helper", &same), to(true, &[]), "nobody can tell which one it means");
    }
}
