//! Everything that needs a linked system. Its sign-in never leaves this.

use std::{sync::Arc, time::Duration};

use futures_util::future::join_all;
use huxflux_commonartifacts::{Code, entered};
use huxflux_files::Files;
use huxflux_kernel::{Error, LinkId, Result, Token, harmless_name};
use huxflux_outbound::{
    App, Credentials, Kept, Network, Outcome, Renewals, SignIns, Trouble, finish, returned, revoke, start,
};
use huxflux_web::Web;
use rusqlite::Connection;
use tokio::{sync::Mutex, time::Instant};
use url::Url;

use crate::{
    commands::end_link::end_link,
    links_model::{LinkProposal, OfferedBot, Pictures, Ready, offered},
    links_protocol::Found,
    links_queries::system_of,
    links_store as store,
    links_there::{There, describe, picture},
};

/// Described by `client.json` in the folder of this crate, which has to be at this address.
const APP: App = App {
    id: "https://huxflux.dev/linked-agents/client.json",
    scopes: "agents:link",
    redirect_path: "/links",
    instead: "So it can't be linked yet.",
};
const PROPOSAL_LASTS: Duration = Duration::from_mins(10);
const MOST_PROPOSALS: usize = 20;

#[derive(Clone)]
struct Proposed {
    id: String,
    since: Instant,
    ready: Ready,
}

/// Where agents outside reach this hub at a time, such as `https://hub.example.com`.
pub type Reached = Arc<dyn Fn(&Connection, i64) -> Result<Option<String>> + Send + Sync>;

#[derive(Clone)]
pub struct Links {
    pub(crate) web: Web,
    pub(crate) files: Files,
    reached: Reached,
    network: Network,
    client_page: Url,
    sign_ins: SignIns,
    /// What the user can agree to. Only in memory, so an unanswered question leaves nothing behind.
    proposals: Arc<Mutex<Vec<Proposed>>>,
    renewals: Renewals,
}

impl Links {
    pub fn new(web: Web, files: Files, reached: Reached) -> Result<Self> {
        Ok(Self {
            web,
            files,
            reached,
            network: Network::new()?,
            client_page: APP.id.parse().map_err(Error::internal)?,
            sign_ins: SignIns::default(),
            proposals: Arc::default(),
            renewals: Renewals::default(),
        })
    }

    /// Looks for the page about this app somewhere else, such as in a test.
    #[must_use]
    pub fn with_client_page(self, client_page: Url) -> Self {
        Self { client_page, ..self }
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.web.store.clock.now().as_millisecond()
    }

    pub(crate) async fn address(&self) -> Result<Option<String>> {
        let (reached, now_ms) = (Arc::clone(&self.reached), self.now_ms());
        self.web.store.read(move |connection| reached(connection, now_ms)).await
    }

    /// Returns the address that the user opens to sign in.
    pub(crate) async fn start_sign_in(&self, address: &str, redirect: String) -> Outcome<String> {
        let url = entered(address)?;
        let (_, api) = describe(&self.network, &url).await?;
        let (started, address) = start(&self.network, APP, url, &api, redirect, &self.client_page).await?;
        self.sign_ins.add(started).await;
        Ok(address)
    }

    /// `address` is where the user's browser came back to. It works once, and links nothing yet.
    pub(crate) async fn finish_sign_in(&self, address: &str) -> Outcome<LinkProposal> {
        let back = returned(address)?;
        let started = self.sign_ins.take(&back).await?;
        let credentials = finish(&self.network, &started, back, self.now_ms()).await?;
        if credentials.renewal.as_ref().is_none_or(|renewal| renewal.refresh_token.is_none()) {
            return Err(Trouble::Broken("its sign-in can't last."));
        }
        let url = started.server;
        let (about, api) = describe(&self.network, &url).await?;
        let (network, token) = (self.network.clone(), credentials.token.clone());
        let there = There { network, url: url.clone(), api: api.clone(), token };
        let (person, bots) = (there.me().await?, there.bots().await?);
        let ready = Ready { system: harmless_name(&about.name), url, api, person, bots, credentials };
        let proposal = LinkProposal {
            id: Token::generate("proposal")?.reveal().to_owned(),
            system: ready.system.clone(),
            url: ready.url.to_string(),
            person: ready.person.clone(),
            bots: offered(&ready.bots),
            can_reach_hub: self.address().await?.is_some(),
        };
        let mut all = self.proposals.lock().await;
        all.retain(|one| one.since.elapsed() < PROPOSAL_LASTS);
        if all.len() >= MOST_PROPOSALS {
            all.remove(0);
        }
        all.push(Proposed { id: proposal.id.clone(), since: Instant::now(), ready });
        Ok(proposal)
    }

    /// It stays for its ten minutes, so that the same command can be sent again after a lost answer.
    pub(crate) async fn proposed(&self, id: &str) -> Result<Ready> {
        let all = self.proposals.lock().await;
        let found = all.iter().find(|one| one.id == id && one.since.elapsed() < PROPOSAL_LASTS);
        let ended = || Error::not_found("proposal_not_found", "This sign-in has ended. Start it again.");
        found.map(|one| one.ready.clone()).ok_or_else(ended)
    }

    /// Fetched once, now. What can't be loaded or isn't safe is left out.
    pub(crate) async fn pictures(&self, url: &Url, bots: &[Found], wanted: &[&str]) -> Pictures {
        let wanted = bots.iter().filter(|bot| wanted.contains(&&*bot.code));
        let load = wanted.filter_map(|bot| {
            let address = bot.picture.as_deref()?;
            Some(async move { Some((bot.code.clone(), picture(&self.network, url, address).await?)) })
        });
        join_all(load).await.into_iter().flatten().collect()
    }

    /// `refused` is a token that the system didn't accept.
    pub(crate) async fn there(&self, link: LinkId, refused: Option<&str>) -> Outcome<There> {
        let system = self.web.store.read(move |connection| system_of(connection, link)).await?;
        let (url, kept) = (entered(&system.url)?, KeptHere { links: self, link });
        let token = self.renewals.token(&self.network, (APP, &url), &kept, self.now_ms(), refused).await?;
        let api = system.api.parse().map_err(Error::internal)?;
        Ok(There { network: self.network.clone(), url, api, token })
    }

    /// Carries out a request, and once more with a new token if the first one wasn't accepted.
    pub(crate) async fn with<T, F: Future<Output = Outcome<T>>>(
        &self,
        link: LinkId,
        work: impl Fn(There) -> F,
    ) -> Outcome<T> {
        let there = self.there(link, None).await?;
        let token = there.token.clone();
        match work(there).await {
            Err(trouble) if trouble.is(Code::NotSignedIn) => {
                work(self.there(link, Some(&token)).await?).await
            }
            other => other,
        }
    }

    /// The bots that its system lists now and that don't work here yet, with their pictures' addresses.
    pub(crate) async fn listed(&self, link: LinkId) -> Outcome<Vec<Found>> {
        self.with(link, async |there: There| there.bots().await).await
    }

    pub(crate) async fn offers(&self, link: LinkId) -> Outcome<Vec<OfferedBot>> {
        let listed = self.listed(link).await?;
        let here = self.web.store.read(move |connection| huxflux_access::bots_of(connection, link)).await?;
        let new: Vec<_> =
            listed.into_iter().filter(|bot| !here.iter().any(|(_, code)| *code == bot.code)).collect();
        Ok(offered(&new))
    }

    /// For after the link is gone here. The keys don't work any more, so this only tells the other system why.
    pub(crate) async fn ending(&self, link: LinkId) -> Option<impl Future<Output = ()> + Send + use<>> {
        let there = self.there(link, None).await.ok()?;
        let kept = KeptHere { links: self, link }.saved().await.ok()?;
        Some(async move {
            if let Err(trouble) = there.end().await {
                tracing::info!("a linked system wasn't told that the link ended: {trouble:?}");
            }
            revoke(&there.network, APP, &there.url, &kept).await;
        })
    }
}

struct KeptHere<'a> {
    links: &'a Links,
    link: LinkId,
}

impl Kept for KeptHere<'_> {
    async fn saved(&self) -> Outcome<Credentials> {
        let link = self.link;
        let found = self.links.web.store.read(move |connection| store::credentials(connection, link)).await?;
        if found.is_none() {
            // The key of this hub's secrets was lost, so the user has to link it again.
            self.ended().await?;
        }
        found.ok_or(Trouble::Refused(Code::NotSignedIn))
    }

    async fn save(&self, new: Credentials) -> Outcome<()> {
        let (store, link) = (&self.links.web.store, self.link);
        Ok(store.write(move |tx| store::save_credentials(tx.connection(), link, &new)).await?)
    }

    /// The person or the system over there has ended it, so its bots may not go on here either.
    async fn ended(&self) -> Outcome<()> {
        let (store, link) = (&self.links.web.store, self.link);
        Ok(store.write(move |tx| end_link(tx, None, link)).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_about_this_client_fits() {
        let client: serde_json::Value = serde_json::from_str(include_str!("../client.json")).unwrap();
        assert_eq!((&client["client_id"], &client["scope"]), (&APP.id.into(), &APP.scopes.into()));
        for redirect in client["redirect_uris"].as_array().unwrap() {
            assert!(APP.check_redirect(redirect.as_str().unwrap()).is_ok(), "{redirect}");
        }
    }
}
