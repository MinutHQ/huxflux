use huxflux_kernel::{ErrorKind, Result, Token};
use reqwest::Client;
use url::Url;

use crate::{
    tunnel_identity::{Identity, PublicKey},
    tunnel_secure::{Secured, connect},
    tunnel_sign_in::{Session, path},
    tunnel_socket::{Bytes, bytes, dial},
};

/// An app that reaches its hub through a relay.
#[derive(Clone, Debug)]
pub struct App {
    pub http: Client,
    pub relay: Url,
    pub hub: String,
    pub key: PublicKey,
    pub identity: Identity,
    /// For a relay that asks who somebody is.
    pub session: Option<Session>,
    /// In place of a session, for a machine that isn't signed in.
    pub pass: Option<Token>,
}

impl App {
    /// Each connection carries one HTTP connection to the hub's API.
    pub async fn connect(&self) -> Result<Secured<impl Bytes + use<>>> {
        let address = path(&self.relay, &["v1", "connect", &self.hub])?;
        let open = |access: Option<String>| {
            let address = address.clone();
            async move { dial(&self.http, address, access.as_deref()).await }
        };
        let access = match &self.session {
            Some(session) => Some(session.access().await?),
            None => self.pass.as_ref().map(|pass| pass.reveal().to_owned()),
        };
        let socket = match (open(access.clone()).await, &self.session, access) {
            (Err(error), Some(session), Some(access)) if error.kind() == ErrorKind::Unauthenticated => {
                open(Some(session.renew(&access).await?)).await?
            }
            (socket, ..) => socket?,
        };
        connect(bytes(socket), &self.identity, self.key).await
    }
}
