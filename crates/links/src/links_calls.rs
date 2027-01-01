//! Brings messages to bots and their answers back. What waits is in the database, so a restart loses nothing.

use futures_util::future::join_all;
use huxflux_access::{is_muted, link, rights};
use huxflux_agents::{
    BotAnswer, ToBot, add_bot_answer, agent, give_up_on_bot, waiting_for_bots, words_for_bot,
};
use huxflux_commonartifacts::Code;
use huxflux_kernel::{LinkId, Result};
use huxflux_outbound::{Outcome, Trouble};
use rusqlite::Connection;

use crate::{
    links_a2a::{Now, Reply, message},
    links_desk::Links,
    links_extension::{Sender, Signed},
    links_model::{Call, wait_ms},
    links_store as store,
    links_there::There,
};

/// How often to try to reach a bot. Altogether that takes about a quarter of an hour.
const MOST_TRIES: u32 = 10;
/// How long a bot may work on a message.
const LONGEST_WORK_MS: i64 = 24 * 60 * 60 * 1000;
const AT_ONCE: usize = 16;

/// Everything for one message that is due.
struct Due {
    to: ToBot,
    call: Call,
    link: LinkId,
    url: String,
    text: String,
    signed: Signed,
    /// The context and the open task there.
    talk: (Option<String>, Option<String>),
}

enum Ready {
    Due(Box<Due>),
    /// Not before this time.
    Later(i64),
    /// It can't be sent any more.
    Never(ToBot, &'static str),
}

impl Links {
    /// Takes every message that is due one step further. Returns when to look again.
    pub(crate) async fn bring_messages(&self) -> Result<Option<i64>> {
        let now_ms = self.now_ms();
        let read = self.web.store.read(move |connection| {
            let waiting = waiting_for_bots(connection)?.into_iter();
            waiting.map(|to| ready(connection, to, now_ms)).collect::<Result<Vec<_>>>()
        });
        let (mut later, mut due) = (Vec::new(), Vec::new());
        for one in read.await? {
            match one {
                Ready::Due(one) => due.push(*one),
                Ready::Later(at_ms) => later.push(at_ms),
                Ready::Never(to, why) => {
                    self.web.store.write(move |tx| give_up_on_bot(tx, to.bot, to.entry, why)).await?;
                }
            }
        }
        while !due.is_empty() {
            let some: Vec<_> = due.drain(..due.len().min(AT_ONCE)).map(|one| self.step(one)).collect();
            for done in join_all(some).await {
                later.extend(done?);
            }
        }
        Ok(later.into_iter().min())
    }

    async fn step(&self, due: Due) -> Result<Option<i64>> {
        let (context, open) = (due.talk.0.as_deref(), due.talk.1.as_deref());
        let words = message(due.to.entry, &due.text, &due.signed, (context, open));
        let (url, words) = (&due.url, &words);
        let asked = self.with(due.link, async |there: There| match &due.call.task {
            Some(task) => there.look(url, task).await,
            None => there.send(url, words).await,
        });
        let asked = asked.await;
        self.settle(due, asked).await
    }

    /// Saves what came of it. Returns when to look again, if it goes on.
    async fn settle(&self, due: Due, asked: Outcome<Reply>) -> Result<Option<i64>> {
        let now_ms = self.now_ms();
        let Due { to, call, .. } = due;
        let (talk_context, talk_task) = due.talk;
        let why = match asked {
            Ok(Reply { context, now: Now::Working(task) }) => {
                let is_new = call.task.is_none();
                let tries = if is_new { 0 } else { call.tries + 1 };
                let next_at_ms = now_ms + wait_ms(tries).min(60_000);
                let call = Call { task: Some(task), tries, next_at_ms, ..call };
                let context = context.or(talk_context);
                let save = self.web.store.write(move |tx| {
                    store::save_talk(tx.connection(), to.bot, to.agent, (context.as_deref(), None))?;
                    store::save_call(tx.connection(), to.entry, to.bot, &call)
                });
                return save.await.map(|()| Some(next_at_ms));
            }
            Ok(Reply { context, now: Now::Said { text, tags, task } }) => {
                let key = format!("bot:{}:{}", to.entry, to.bot);
                let answer = BotAnswer { text, tags, key, is_last: true };
                let context = context.or(talk_context);
                let save = self.web.store.write(move |tx| {
                    let talk = (context.as_deref(), task.as_deref());
                    store::save_talk(tx.connection(), to.bot, to.agent, talk)?;
                    store::end_call(tx.connection(), to.entry, to.bot)?;
                    add_bot_answer(tx, to.bot, to.entry, answer)
                });
                return save.await.map(|()| None);
            }
            Ok(Reply { now: Now::Nothing { failed: false }, .. }) => "It has nothing to say to this.",
            Ok(Reply { now: Now::Nothing { failed: true }, .. }) => "It tried, and it didn't work.",
            Err(Trouble::Here(error)) if error.code() == "link_not_found" => return Ok(None),
            Err(Trouble::Here(error)) => return Err(error),
            Err(trouble) if trouble.is(Code::NotSignedIn) => "The link has ended.",
            Err(trouble) if is_passing(&trouble) => {
                if call.tries < MOST_TRIES {
                    let next_at_ms = now_ms + wait_ms(call.tries);
                    let call = Call { tries: call.tries + 1, next_at_ms, ..call };
                    let save = move |tx: &mut huxflux_store::Tx<'_>| {
                        store::save_call(tx.connection(), to.entry, to.bot, &call)
                    };
                    return self.web.store.write(save).await.map(|()| Some(next_at_ms));
                }
                "It can't be reached at the moment."
            }
            // The task or the conversation over there may be gone, so it starts a new one.
            Err(_) if call.task.is_none() && (talk_context.is_some() || talk_task.is_some()) => {
                let forget = move |tx: &mut huxflux_store::Tx<'_>| {
                    store::save_talk(tx.connection(), to.bot, to.agent, (None, None))
                };
                return self.web.store.write(forget).await.map(|()| Some(now_ms));
            }
            Err(_) => "It doesn't accept this message.",
        };
        let give_up = self.web.store.write(move |tx| {
            store::end_call(tx.connection(), to.entry, to.bot)?;
            give_up_on_bot(tx, to.bot, to.entry, why)
        });
        give_up.await.map(|()| None)
    }
}

fn is_passing(trouble: &Trouble) -> bool {
    matches!(trouble, Trouble::Unavailable) || trouble.is(Code::RateLimited)
}

fn ready(connection: &Connection, to: ToBot, now_ms: i64) -> Result<Ready> {
    let way = store::way(connection, to.bot)?.filter(|_| rights(connection, to.bot).is_ok());
    let Some((id, url)) = way else { return Ok(Ready::Never(to, "It doesn't work here any more.")) };
    if is_muted(connection, to.bot, Some(to.agent))? {
        return Ok(Ready::Never(to, "You have muted it."));
    }
    let first = Call { began_at_ms: now_ms, ..Call::default() };
    let call = store::call(connection, to.entry, to.bot)?.unwrap_or(first);
    if now_ms - call.began_at_ms > LONGEST_WORK_MS {
        return Ok(Ready::Never(to, "It took longer than a day."));
    }
    if call.next_at_ms > now_ms {
        return Ok(Ready::Later(call.next_at_ms));
    }
    let Some(text) = words_for_bot(connection, to.entry)? else {
        return Ok(Ready::Never(to, "The message is gone."));
    };
    let person = link(connection, id)?.person;
    let from = if to.by_worker {
        Sender::Agent { name: agent(connection, to.agent)?.name }
    } else {
        Sender::Person(person.clone())
    };
    let signed = Signed { from: Some(from), person: Some(person), tags: Vec::new() };
    let talk = store::talk(connection, to.bot, to.agent)?;
    Ok(Ready::Due(Box::new(Due { to, call, link: id, url, text, signed, talk })))
}
