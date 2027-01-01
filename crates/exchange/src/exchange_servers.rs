//! Which other servers the user has connected, and as whom.

use huxflux_commonartifacts::{Code, Description, Me, entered};
use huxflux_files::Files;
use huxflux_kernel::{Error, Result, ServerId};
use huxflux_policy::Caller;
use huxflux_web::Web;
use url::Url;

use crate::{
    commands::save_server::save_server,
    exchange_model::{Server, server_not_found},
    exchange_remote::{For, Remote, describe},
    exchange_store as store,
};
use huxflux_outbound::{self as oauth, App, Credentials, Kept, Network, Outcome, Renewals, SignIns, Trouble};

/// Described by `client.json` in the folder of this crate, which has to be at this address.
const APP: App = App {
    id: "https://huxflux.dev/common-artifacts/client.json",
    scopes: "artifacts:read artifacts:use artifacts:comment artifacts:write",
    redirect_path: "/artifact-servers",
    instead: "Make a token there and paste it.",
};

/// Everything that needs another server. Tokens never leave it.
#[derive(Clone)]
pub struct Exchange {
    pub(crate) web: Web,
    pub(crate) files: Files,
    network: Network,
    /// Tells other servers about this client.
    client_page: Url,
    sign_ins: SignIns,
    renewals: Renewals,
}

impl Exchange {
    pub fn new(web: Web, files: Files) -> Result<Self> {
        let (sign_ins, renewals) = (SignIns::default(), Renewals::default());
        let client_page = APP.id.parse().map_err(Error::internal)?;
        Ok(Self { web, files, network: Network::new()?, client_page, sign_ins, renewals })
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
            oauth::start(&self.network, APP, server, &api, redirect, &self.client_page).await?;
        self.sign_ins.add(started).await;
        Ok(address)
    }

    /// `address` is where the user's browser came back to. It works once.
    pub(crate) async fn finish_sign_in(&self, address: &str) -> Outcome<ServerId> {
        let back = oauth::returned(address)?;
        let started = self.sign_ins.take(&back).await?;
        let credentials = oauth::finish(&self.network, &started, back, self.now_ms()).await?;
        let (about, api) = describe(&self.network, &started.server).await?;
        self.connect_as(started.server, about, api, credentials).await
    }

    pub(crate) async fn remote(&self, id: ServerId) -> Outcome<(Server, Remote)> {
        let (server, _) = self.saved(id).await?;
        let url = entered(&server.url)?;
        let kept = KeptHere { exchange: self, id };
        let token = self.renewals.token(&self.network, (APP, &url), &kept, self.now_ms(), None).await?;
        let api = server.api.parse().map_err(Error::internal)?;
        Ok((server, Remote { network: self.network.clone(), server: url, api, token }))
    }

    async fn saved(&self, id: ServerId) -> Outcome<(Server, Credentials)> {
        let read = self.web.store.read(move |connection| {
            let server = store::server(connection, id)?.ok_or_else(server_not_found)?;
            Ok((server, store::credentials(connection, id)?))
        });
        let (server, credentials) = read.await?;
        Ok((server, credentials.ok_or(Trouble::Refused(Code::NotSignedIn))?))
    }

    /// After disconnecting: ends the sign-in at the server too.
    pub(crate) async fn ending(&self, id: ServerId) -> Option<impl Future<Output = ()> + Send + use<>> {
        let (server, credentials) = self.saved(id).await.ok()?;
        let (network, url) = (self.network.clone(), entered(&server.url).ok()?);
        Some(async move { oauth::revoke(&network, APP, &url, &credentials).await })
    }
}

struct KeptHere<'a> {
    exchange: &'a Exchange,
    id: ServerId,
}

impl Kept for KeptHere<'_> {
    async fn saved(&self) -> Outcome<Credentials> {
        Ok(self.exchange.saved(self.id).await?.1)
    }

    async fn save(&self, new: Credentials) -> Outcome<()> {
        let (store, id) = (&self.exchange.web.store, self.id);
        Ok(store.write(move |tx| store::save_credentials(tx.connection(), id, &new)).await?)
    }

    /// The user can sign in again.
    async fn ended(&self) -> Outcome<()> {
        let (store, id) = (&self.exchange.web.store, self.id);
        Ok(store.write(move |tx| store::sign_out(tx.connection(), id)).await?)
    }
}

/// A name from elsewhere, for one line.
pub(crate) fn plain(name: &str) -> String {
    let name: String = name.trim().chars().filter(|letter| !letter.is_control()).take(100).collect();
    if name.is_empty() { "Without a name".into() } else { name }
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
