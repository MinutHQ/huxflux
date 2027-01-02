//! Which other servers the user has connected, and as whom.

use std::sync::Arc;

use huxflux_commonartifacts::{Code, Description, Me, entered};
use huxflux_files::Files;
use huxflux_kernel::{Error, Result, ServerId};
use huxflux_policy::Caller;
use huxflux_web::Web;
use tokio::{sync::Mutex, time::Instant};
use url::Url;

use crate::{
    commands::save_server::save_server,
    exchange_credentials::Credentials,
    exchange_model::{Server, server_not_found},
    exchange_network::Network,
    exchange_oauth::{self as oauth, CLIENT_ID, Started},
    exchange_pace::Pace,
    exchange_remote::{For, Remote, describe},
    exchange_store as store,
    exchange_trouble::{Outcome, Trouble},
};

const SIGN_IN_LASTS: std::time::Duration = std::time::Duration::from_mins(10);
const MOST_SIGN_INS: usize = 20;

/// Everything that needs another server. Tokens never leave it.
#[derive(Clone)]
pub struct Exchange {
    pub(crate) web: Web,
    pub(crate) files: Files,
    network: Network,
    /// Tells other servers about this client.
    client_page: Url,
    /// Those that the user has started.
    sign_ins: Arc<Mutex<Vec<(Instant, Started)>>>,
    /// One at a time: many servers end a sign-in when the same refresh token comes twice.
    renewing: Arc<Mutex<()>>,
    pub(crate) pace: Pace,
}

fn signed_out() -> Trouble {
    Trouble::Refused(Code::NotSignedIn)
}

impl Exchange {
    pub fn new(web: Web, files: Files) -> Result<Self> {
        let (sign_ins, renewing, pace) = (Arc::default(), Arc::default(), Pace::default());
        let client_page = CLIENT_ID.parse().map_err(Error::internal)?;
        Ok(Self { web, files, network: Network::new()?, client_page, sign_ins, renewing, pace })
    }

    /// Looks for that page somewhere else, such as in a test.
    #[must_use]
    pub fn with_client_page(self, client_page: Url) -> Self {
        Self { client_page, ..self }
    }

    fn now_ms(&self) -> i64 {
        self.web.store.clock.now().as_millisecond()
    }

    pub(crate) async fn connect(&self, address: &str, token: String) -> Outcome<ServerId> {
        let server = entered(address)?;
        let (about, api) = describe(&self.network, &server).await?;
        self.connect_as(server, about, api, Credentials::pasted(token)).await
    }

    /// Asks the server for whom this token is, and keeps both.
    async fn connect_as(
        &self,
        server: Url,
        about: Description,
        api: Url,
        credentials: Credentials,
    ) -> Outcome<ServerId> {
        let token = credentials.token.clone();
        let remote = Remote { network: self.network.clone(), server, api, token };
        let me: Me = remote.get(&["me"], &For::Person).await?;
        let new = Server {
            id: ServerId::generate(),
            url: remote.server.into(),
            name: plain(&about.name),
            person: me.id,
            person_name: plain(&me.name),
            features: about.features,
            limits: about.limits,
            signed_in: true,
            api: remote.api.into(),
            created_at_ms: self.now_ms(),
        };
        Ok(self.web.store.write(move |tx| save_server(tx, Caller::User, new, &credentials)).await?)
    }

    /// Returns the address that the user opens to sign in.
    pub(crate) async fn start_sign_in(&self, address: &str, redirect: String) -> Outcome<String> {
        let server = entered(address)?;
        let (_, api) = describe(&self.network, &server).await?;
        let (started, address) =
            oauth::start(&self.network, server, &api, redirect, &self.client_page).await?;
        let mut sign_ins = self.sign_ins.lock().await;
        sign_ins.retain(|(since, _)| since.elapsed() < SIGN_IN_LASTS);
        if sign_ins.len() >= MOST_SIGN_INS {
            sign_ins.remove(0);
        }
        sign_ins.push((Instant::now(), started));
        Ok(address)
    }

    /// `address` is where the user's browser came back to. It works once.
    pub(crate) async fn finish_sign_in(&self, address: &str) -> Outcome<ServerId> {
        let back = oauth::returned(address)?;
        let started = {
            let mut sign_ins = self.sign_ins.lock().await;
            sign_ins.retain(|(since, _)| since.elapsed() < SIGN_IN_LASTS);
            let place = sign_ins.iter().position(|(_, started)| started.state == back.state);
            place.map(|place| sign_ins.remove(place).1)
        };
        let unknown = || Error::not_found("sign_in_not_found", "This sign-in has ended. Start it again.");
        let started = started.ok_or_else(unknown)?;
        let credentials = oauth::finish(&self.network, &started, back, self.now_ms()).await?;
        let (about, api) = describe(&self.network, &started.server).await?;
        self.connect_as(started.server, about, api, credentials).await
    }

    pub(crate) async fn remote(&self, id: ServerId) -> Outcome<(Server, Remote)> {
        let (server, mut credentials) = self.saved(id).await?;
        let url = entered(&server.url)?;
        if credentials.due(self.now_ms()).is_some() {
            credentials = self.renewed(id, &url).await?;
        }
        let api = server.api.parse().map_err(Error::internal)?;
        let remote = Remote { network: self.network.clone(), server: url, api, token: credentials.token };
        Ok((server, remote))
    }

    async fn saved(&self, id: ServerId) -> Outcome<(Server, Credentials)> {
        let read = self.web.store.read(move |connection| {
            let server = store::server(connection, id)?.ok_or_else(server_not_found)?;
            Ok((server, store::credentials(connection, id)?))
        });
        let (server, credentials) = read.await?;
        Ok((server, credentials.ok_or_else(signed_out)?))
    }

    async fn renewed(&self, id: ServerId, url: &Url) -> Outcome<Credentials> {
        let _one = self.renewing.lock().await;
        let (_, old) = self.saved(id).await?;
        // Someone else may have been faster.
        let Some(due) = old.due(self.now_ms()) else { return Ok(old) };
        let new = match oauth::renew(&self.network, url, due, self.now_ms()).await {
            Ok(new) => new,
            Err(Trouble::Refused(..)) => {
                self.web.store.write(move |tx| store::sign_out(tx.connection(), id)).await?;
                return Err(signed_out());
            }
            Err(trouble) => return Err(trouble),
        };
        let saved = new.clone();
        self.web.store.write(move |tx| store::save_credentials(tx.connection(), id, &saved)).await?;
        Ok(new)
    }

    /// After disconnecting: ends the sign-in at the server too.
    pub(crate) async fn ending(&self, id: ServerId) -> Option<impl Future<Output = ()> + Send + use<>> {
        let (server, credentials) = self.saved(id).await.ok()?;
        let (network, url) = (self.network.clone(), entered(&server.url).ok()?);
        Some(async move { oauth::revoke(&network, &url, &credentials).await })
    }
}

/// A name from elsewhere, for one line.
pub(crate) fn plain(name: &str) -> String {
    let name: String = name.trim().chars().filter(|letter| !letter.is_control()).take(100).collect();
    if name.is_empty() { "Without a name".into() } else { name }
}
