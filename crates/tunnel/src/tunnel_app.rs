use huxflux_kernel::{Error, Result};
use reqwest::Client;
use url::Url;

use crate::{
    tunnel_identity::{Identity, PublicKey},
    tunnel_secure::{Secured, connect},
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
}

impl App {
    /// Each connection carries one HTTP connection to the hub's API.
    pub async fn connect(&self) -> Result<Secured<impl Bytes + use<>>> {
        let mut address = self.relay.clone();
        let not_an_address = || Error::invalid("invalid_relay", "This is not the address of a relay.");
        address
            .path_segments_mut()
            .map_err(|()| not_an_address())?
            .pop_if_empty()
            .extend(["v1", "connect", &self.hub]);
        let socket = dial(&self.http, address, None).await?;
        connect(bytes(socket), &self.identity, self.key).await
    }
}
