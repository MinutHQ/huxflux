use std::sync::{Arc, Mutex, PoisonError};

use huxflux_sdk as sdk;

use crate::bindings_data::{Command, HubProblem, HubState, Phone, Result, UnsentEdit, Update};

/// One hub that this app is paired with.
#[derive(uniffi::Object)]
pub struct Hub(pub(crate) sdk::Hub);

/// The state of a hub, one after the other.
#[derive(uniffi::Object)]
pub struct States {
    hub: sdk::Hub,
    last: Mutex<Option<sdk::HubState>>,
}

/// Data that is kept up to date until this is closed.
#[derive(uniffi::Object)]
pub struct Following(sdk::Following);

/// A file on its way. It tries again until it is done, refused or closed.
#[derive(uniffi::Object)]
pub struct Transfer(sdk::Transfer);

/// A server of an agent, shown on this device until this is closed.
#[derive(uniffi::Object)]
pub struct Preview(sdk::Preview);

/// Answers one open page of an artifact. Nothing is saved before `decide(true)`.
#[derive(uniffi::Object)]
pub struct PageData(sdk::PageData);

/// Carries messages between one open editor and the hub. The editor leaves when this is closed.
#[derive(uniffi::Object)]
pub struct Editing(sdk::Editing);

#[uniffi::export]
impl Editing {
    /// Give it each message of the editor, as JSON. It doesn't wait.
    pub fn hear(&self, message: &str) {
        self.0.hear(message);
    }

    /// Waits for the next message for the editor, as JSON.
    pub async fn next(&self) -> Result<String> {
        Ok(self.0.next().await?)
    }
}

#[uniffi::export]
impl PageData {
    /// `asked` is what comes behind the address `ask`. The answer is for the page, also if something went wrong.
    pub async fn answer(&self, asked: String) -> String {
        self.0.answer(&asked).await
    }

    /// Waits until the page wants to save something for the first time. Ask the user then.
    pub async fn wants_to_save(&self) -> Result<()> {
        Ok(self.0.wants_to_save().await?)
    }

    /// What the user said. A no counts until the page is opened again.
    pub fn decide(&self, agrees: bool) {
        self.0.decide(agrees);
    }
}

#[uniffi::export]
impl Hub {
    /// For a page that has `data`. `agreed` is whether the user has said yes for this artifact before.
    pub fn page_data(&self, artifact: &str, agreed: bool) -> Arc<PageData> {
        Arc::new(PageData(self.0.page_data(artifact, agreed)))
    }

    /// For an open editor of this artifact. Use one for each.
    pub fn edit(&self, artifact: &str) -> Arc<Editing> {
        Arc::new(Editing(self.0.edit(artifact)))
    }

    /// What the user wrote in artifacts and the hub doesn't have yet. It is sent without an editor too.
    pub fn unsent_edits(&self) -> Vec<UnsentEdit> {
        self.0.unsent_edits().into_iter().map(Into::into).collect()
    }

    pub async fn forget_edit(&self, key: String) -> Result<()> {
        Ok(self.0.forget_edit(key).await?)
    }

    pub fn id(&self) -> String {
        self.0.id().to_owned()
    }

    pub fn state(&self) -> HubState {
        self.0.state().into()
    }

    /// To hear of each change of the state.
    pub fn states(&self) -> Arc<States> {
        Arc::new(States { hub: self.0.clone(), last: Mutex::default() })
    }

    /// Asks once. `path` is as in the API, such as `/v1/search?text=map`.
    pub async fn get(&self, path: String) -> Result<String> {
        Ok(self.0.get(path).await?)
    }

    /// Asks for `path` and keeps the answer up to date. `topics` are those of the events that can change it.
    pub fn follow(&self, path: String, topics: Vec<String>) -> Arc<Following> {
        Arc::new(Following(self.0.follow(path, topics)))
    }

    /// The same, but it goes on after `set_active(false)`, such as for `/v1/needs-you` without a window.
    pub fn follow_in_background(&self, path: String, topics: Vec<String>) -> Arc<Following> {
        Arc::new(Following(self.0.follow_in_background(path, topics)))
    }

    /// Workspaces whose changed files the app shows now.
    pub fn show(&self, workspaces: Vec<String>) {
        self.0.show(workspaces);
    }

    /// Agents whose chats the user has in front of them now. No device is notified about them, also not later. Call it
    /// with nothing when the window is in the background, or when nobody has used the device for some minutes.
    pub fn looking_at(&self, agents: Vec<String>) {
        self.0.looking_at(agents);
    }

    /// Changes something, once. Returns the key of the command as soon as it is saved on this device.
    pub async fn send(&self, method: String, path: String, body: Option<String>) -> Result<String> {
        Ok(self.0.send(method, path, body).await?)
    }

    /// Sends something secret and returns the hub's answer. It is never saved on this device. Without a connection it
    /// fails at once and isn't sent later.
    pub async fn send_unsaved(&self, method: String, path: String, body: Option<String>) -> Result<String> {
        Ok(self.0.send_unsaved(method, path, body).await?)
    }

    /// Waits for the hub's answer to a command. An error is final.
    pub async fn outcome(&self, key: String) -> Result<String> {
        Ok(self.0.outcome(key).await?)
    }

    /// Those that wait to be sent, and those that failed until `forget`.
    pub fn commands(&self) -> Vec<Command> {
        self.0.commands().into_iter().map(Into::into).collect()
    }

    pub async fn forget(&self, key: String) -> Result<()> {
        Ok(self.0.forget(key).await?)
    }

    pub fn upload(&self, file: String) -> Arc<Transfer> {
        Arc::new(Transfer(self.0.upload(file.into())))
    }

    /// Saves the file with this SHA-256 at `to`, once it is complete and right.
    pub fn download(&self, hash: &str, to: String) -> Result<Arc<Transfer>> {
        Ok(Arc::new(Transfer(self.0.download(hash, to.into())?)))
    }

    /// Opens a server from `/v1/processes` on this device.
    pub async fn preview(
        &self,
        workspace: String,
        process: String,
        port: u16,
        by_address: bool,
    ) -> Result<Arc<Preview>> {
        Ok(Arc::new(Preview(self.0.preview(workspace, process, port, by_address).await?)))
    }

    /// Lets the hub send notifications to this phone. Do it at each start, because the token can change.
    pub async fn register_phone(&self, phone: Phone) -> Result<()> {
        Ok(self.0.register_phone(phone.into()).await?)
    }
}

#[uniffi::export]
impl States {
    /// Returns the state now, and after that waits until it is another one. An error means that the hub was removed.
    pub async fn next(&self) -> Result<HubState> {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let next = match last {
            None => self.hub.state(),
            Some(last) => self.hub.next_state(last).await?,
        };
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(next.clone());
        Ok(next.into())
    }
}

#[uniffi::export]
impl Following {
    /// Waits for the next update.
    pub async fn next(&self) -> Result<Update> {
        Ok(self.0.next().await?.into())
    }

    /// Adds 50 older entries of a chat, which then come as an update. Returns whether there can be more.
    pub async fn load_older(&self) -> Result<bool> {
        Ok(self.0.load_older().await?)
    }
}

#[uniffi::export]
impl Transfer {
    /// In bytes.
    pub fn done(&self) -> u64 {
        self.0.done()
    }

    /// 0 until it is known.
    pub fn total(&self) -> u64 {
        self.0.total()
    }

    /// The SHA-256 of the file, which is its name in messages.
    pub async fn finish(&self) -> Result<String> {
        Ok(self.0.finish().await?)
    }
}

#[uniffi::export]
impl Preview {
    pub fn origin(&self) -> String {
        self.0.origin.clone()
    }

    /// Lets one browser in.
    pub fn link(&self) -> String {
        self.0.link.clone()
    }

    /// Lets one more browser in, for two minutes and once.
    pub async fn another_link(&self) -> Result<String> {
        self.0.another_link().await.map_err(HubProblem::from)
    }
}
