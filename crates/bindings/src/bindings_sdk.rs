use std::sync::Arc;

use huxflux_sdk as sdk;

use crate::{
    bindings_data::{Adapter, KeyStore, Result},
    bindings_hub::Hub,
};

/// Where an app begins: the hubs it is paired with.
#[derive(uniffi::Object)]
pub struct Sdk(sdk::Sdk);

/// Show `address` and `code` to the user, and then wait for `finish`.
#[derive(uniffi::Object)]
pub struct SignIn(sdk::SignIn);

/// `folder` belongs to the SDK, and `name` tells the user which device this is. Connects to all hubs at once.
#[uniffi::export]
pub async fn open_sdk(folder: String, name: String, keys: Arc<dyn KeyStore>) -> Result<Arc<Sdk>> {
    let opened = sdk::Sdk::open(folder.into(), name, Arc::new(Adapter(keys))).await?;
    Ok(Arc::new(Sdk(opened)))
}

#[uniffi::export]
impl Sdk {
    pub fn hubs(&self) -> Vec<Arc<Hub>> {
        self.0.hubs().into_iter().map(|hub| Arc::new(Hub(hub))).collect()
    }

    pub fn hub(&self, id: &str) -> Option<Arc<Hub>> {
        self.0.hub(id).map(|hub| Arc::new(Hub(hub)))
    }

    /// With the link from a QR code. It works from anywhere.
    pub async fn pair(&self, link: String) -> Result<Arc<Hub>> {
        Ok(Arc::new(Hub(self.0.pair(link).await?)))
    }

    /// With a code that the user types, at an address in reach. Only with HTTPS, or on this computer.
    pub async fn pair_at_home(&self, address: String, code: String) -> Result<Arc<Hub>> {
        Ok(Arc::new(Hub(self.0.pair_at_home(address, code).await?)))
    }

    /// With the token that a hub keeps in the file `local-token` for apps on the same computer.
    pub async fn add_with_token(&self, address: String, token: String) -> Result<Arc<Hub>> {
        Ok(Arc::new(Hub(self.0.add_with_token(address, token).await?)))
    }

    /// Forgets the hub with everything that is saved of it here, and gives up the access.
    pub async fn remove(&self, hub: String) -> Result<()> {
        Ok(self.0.remove(&hub).await?)
    }

    /// For a relay that asks who the user is.
    pub async fn sign_in(&self, relay: String) -> Result<Arc<SignIn>> {
        Ok(Arc::new(SignIn(self.0.sign_in(relay).await?)))
    }

    /// Saves everything and ends all work, so that the folder can be opened again, even if the app still has a `Hub` or
    /// something that came from one. Those do nothing more afterwards.
    pub async fn end(&self) {
        self.0.end().await;
    }

    /// Call it when the system says so.
    pub fn network_changed(&self) {
        self.0.network_changed();
    }

    /// Whether the app runs on the computer of a machine, by what its `computer` says in `/v1/machines`. The hub itself
    /// can be somewhere else. Never true on a phone.
    pub async fn is_this_computer(&self, computer: String) -> bool {
        self.0.is_this_computer(computer).await
    }

    /// Whether the user sees the app.
    pub fn set_active(&self, is_active: bool) {
        self.0.set_active(is_active);
    }
}

#[uniffi::export]
impl SignIn {
    pub fn address(&self) -> String {
        self.0.address.clone()
    }

    pub fn code(&self) -> String {
        self.0.code.clone()
    }

    /// Returns the email address of the user once they have signed in.
    pub async fn finish(&self) -> Result<String> {
        Ok(self.0.finish().await?)
    }
}
