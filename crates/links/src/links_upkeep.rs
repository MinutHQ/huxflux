//! Keeps what both systems know of each other the same.

use std::collections::BTreeSet;

use huxflux_access::{bots_of, drop_unlisted};
use huxflux_kernel::{ConnectionId, LinkId, Result};
use huxflux_outbound::{Outcome, Trouble};
use huxflux_store::{NewEvent, Tx};

use crate::{
    links_desk::Links,
    links_events::LinksEvent,
    links_model::{System, wait_ms},
    links_protocol::Found,
    links_queries::{is_told, news},
    links_store as store,
    links_there::There,
};

const HOUR_MS: i64 = 60 * 60 * 1000;

impl Links {
    /// Tells other systems what is new here, and reads once an hour which bots they still list. Returns when to look
    /// again.
    pub(crate) async fn keep_up(&self) -> Result<Option<i64>> {
        let address = self.address().await?;
        let mut next: Option<i64> = None;
        for system in self.web.store.read(store::systems).await? {
            let now_ms = self.now_ms();
            let mut again = system.next_at_ms;
            if system.next_at_ms <= now_ms {
                let (link, tries) = (system.link, system.tries);
                let done = self.keep_up_with(system, address.clone()).await;
                match done {
                    Ok(()) => again = now_ms + HOUR_MS,
                    Err(Trouble::Here(error)) if error.code() != "link_not_found" => return Err(error),
                    Err(trouble) => {
                        tracing::info!("a linked system can't be told the news: {trouble:?}");
                        again = now_ms + wait_ms(tries);
                        self.web
                            .store
                            .write(move |tx| store::try_again(tx.connection(), link, again))
                            .await?;
                    }
                }
            }
            next = Some(next.map_or(again, |next| next.min(again)));
        }
        Ok(next)
    }

    async fn keep_up_with(&self, system: System, address: Option<String>) -> Outcome<()> {
        let link = system.link;
        if self.now_ms() - system.read_at_ms >= HOUR_MS {
            let listed = self.listed(link).await?;
            let now_ms = self.now_ms();
            self.web.store.write(move |tx| take_in(tx, link, &listed, now_ms)).await?;
        }
        let new = self.web.store.read(move |connection| {
            let news = news(connection, link, address.as_deref())?;
            Ok((bots_of(connection, link)?, news))
        });
        let (bots, news) = new.await?;
        if is_told(&system, &news) {
            return Ok(());
        }
        self.with(link, async |there: There| there.tell(&news).await).await?;
        let (mark, with_keys) = (news.mark(), news.agents.into_iter().filter(|one| one.key.is_some()));
        let with_keys: BTreeSet<String> = with_keys.map(|one| one.id).collect();
        let sent = bots.into_iter().filter(|(_, code)| with_keys.contains(code)).map(|(bot, _)| bot);
        let sent: Vec<ConnectionId> = sent.collect();
        let save = self.web.store.write(move |tx| {
            for bot in sent {
                store::forget_key(tx.connection(), bot)?;
            }
            store::save_told(tx.connection(), link, &mark)?;
            changed(tx, link)
        });
        Ok(save.await?)
    }
}

fn changed(tx: &mut Tx<'_>, link: LinkId) -> Result<()> {
    tx.publish(NewEvent::new(format!("link:{link}"), None, &LinksEvent::Changed { id: link })?)
}

fn take_in(tx: &mut Tx<'_>, link: LinkId, listed: &[Found], now_ms: i64) -> Result<()> {
    let codes = listed.iter().map(|bot| bot.code.clone()).collect();
    let dropped = drop_unlisted(tx, link, &codes)?;
    for (bot, code) in bots_of(tx.connection(), link)? {
        if let Some(found) = listed.iter().find(|found| found.code == code) {
            store::save_address(tx.connection(), bot, &found.address)?;
        }
    }
    store::save_read(tx.connection(), link, now_ms)?;
    if dropped.is_empty() { Ok(()) } else { changed(tx, link) }
}
