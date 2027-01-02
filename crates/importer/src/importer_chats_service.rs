use std::{collections::BTreeSet, time::Duration};

use huxflux_kernel::{Result, Service};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{ChatPart, READ_CHAT, ReadChat};
use huxflux_sandboxes::wake_sandbox;
use huxflux_store::{NewEvent, Store, Tx};
use tokio::{sync::broadcast::error::RecvError, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{
    importer_chats_model::ImportedChat,
    importer_chats_steps::{WholeChat, save},
    importer_chats_store as store,
    importer_events::ImportEvent,
};

pub(crate) const TOPIC: &str = "import";
const CONNECTED: &str = "machine.connected";
/// A long chat is read from a slow disk, and the harness may have to be downloaded.
const PATIENCE: Duration = Duration::from_mins(10);
/// The event about a connection can come before questions get through.
const AGAIN: Duration = Duration::from_mins(1);

/// Imports the chats that the user picked.
pub struct ChatsService {
    pub store: Store,
    pub live: Live,
}

pub(crate) fn tell(tx: &mut Tx<'_>, actor: Option<String>, harness: &str, session: &str) -> Result<()> {
    let Some(chat) = store::find(tx.connection(), harness, session)? else { return Ok(()) };
    tx.publish(NewEvent::new(TOPIC, actor, &ImportEvent::ChatChanged(chat))?)
}

#[async_trait::async_trait]
impl Service for ChatsService {
    fn name(&self) -> &'static str {
        "imported chats"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        loop {
            let are_left = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                // Each is saved as a whole, so this can end anywhere.
                left = self.work() => left.unwrap_or_else(|error| {
                    tracing::error!("importing chats failed: {error}");
                    true
                }),
            };
            loop {
                tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    () = sleep(AGAIN), if are_left => break,
                    event = events.recv() => match event {
                        Ok(event) if event.topic != TOPIC && event.kind != CONNECTED => {}
                        Ok(_) | Err(RecvError::Lagged(_)) => break,
                        Err(RecvError::Closed) => {
                            stop.cancelled().await;
                            return Ok(());
                        }
                    }
                }
            }
        }
    }
}

impl ChatsService {
    /// Returns whether some still wait for their machine.
    async fn work(&self) -> Result<bool> {
        let mut away = BTreeSet::new();
        loop {
            let without = away.clone();
            let next = self.store.read(move |connection| store::next_waiting(connection, &without));
            let Some(next) = next.await? else {
                return Ok(!away.is_empty());
            };
            let (machine, harness) = (next.machine, next.harness.clone());
            let session = next.session.clone();
            let Err(error) = self.import(next).await else { continue };
            if error.code() == "machine_not_connected" {
                away.insert(machine);
                // The user wants it, so a paused one starts.
                self.store.write(move |tx| wake_sandbox(tx, Caller::User, machine)).await?;
                continue;
            }
            tracing::warn!("a chat was not imported: {error}");
            let end = move |tx: &mut Tx<'_>| {
                store::failed(tx.connection(), &harness, &session, &error)?;
                tell(tx, None, &harness, &session)
            };
            self.store.write(end).await?;
        }
    }

    async fn import(&self, chat: ImportedChat) -> Result<()> {
        let mut wanted = ReadChat {
            harness: chat.harness.clone(),
            account: chat.account,
            session: chat.session.clone(),
            folder: chat.folder.clone(),
            after: 0,
        };
        let mut whole = WholeChat { said: Vec::new(), repository: None };
        loop {
            self.live.note_use(chat.machine, self.store.clock.now().as_millisecond());
            let part: ChatPart = self.live.ask(chat.machine, READ_CHAT, &wanted, PATIENCE).await?;
            let is_last = !part.more || part.said.is_empty();
            whole.said.extend(part.said);
            whole.repository = part.repository;
            wanted.after = whole.said.len();
            if is_last {
                break;
            }
        }
        self.store.write(move |tx| save(tx, chat, whole)).await
    }
}
