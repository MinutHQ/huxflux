use huxflux_kernel::{MachineId, Result, Service};
use huxflux_pulls::CodeHosts;
use huxflux_store::{NewEvent, Store, Tx};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::{
    importer_copy::{EarlierDatabase, remove_copies},
    importer_earlier_store as earlier,
    importer_folder::check_folder,
    importer_http::Copies,
    importer_model::{Import, ImportState, Kind, NewImport, Odd, is_news, shortened},
    importer_plan::{PlannedAgent, PlannedRepository},
    importer_preview::{Ready, prepare},
    importer_running::is_running,
    importer_steps::{self, Conversation},
    importer_store,
    importer_tasks::PlannedTask,
};

enum Thing {
    Repository(PlannedRepository),
    Agent(PlannedAgent),
    Task(PlannedTask),
}

impl Thing {
    fn name(&self) -> &str {
        match self {
            Self::Repository(one) => &one.name,
            Self::Agent(one) => &one.name,
            Self::Task(one) => &one.name,
        }
    }
}

const TOPIC: &str = "import";

/// Does the work of an import that the user started.
pub struct ImporterService {
    pub store: Store,
    pub hosts: CodeHosts,
    pub copies: Copies,
}

pub(crate) fn tell(tx: &mut Tx<'_>, actor: Option<String>) -> Result<()> {
    let data = serde_json::to_value(importer_store::import(tx.connection())?)?;
    tx.publish(NewEvent { topic: TOPIC.into(), kind: "import.changed", actor, data })
}

#[async_trait::async_trait]
impl Service for ImporterService {
    fn name(&self) -> &'static str {
        "importer"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        remove_copies(self.copies.folder.clone()).await;
        self.warn().await;
        loop {
            // The one that a stop interrupted goes on, too.
            if let Err(error) = self.work(&stop).await {
                tracing::error!("importing failed: {error}");
            }
            loop {
                tokio::select! {
                    () = stop.cancelled() => return Ok(()),
                    event = events.recv() => match event {
                        Ok(event) if event.topic != TOPIC => {}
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

impl ImporterService {
    /// Both would work in the same folders.
    async fn warn(&self) {
        let last = self.store.read(importer_store::import).await.ok().flatten();
        let Some(folder) = last.as_ref().and_then(|last| check_folder(&last.folder).ok()) else { return };
        if is_running(folder, &self.copies.ports).await.unwrap_or(false) {
            tracing::warn!("the earlier Huxflux is running again. Stop it, or both work in the same folders");
        }
    }

    async fn work(&self, stop: &CancellationToken) -> Result<()> {
        let last = self.store.read(importer_store::import).await?;
        let Some(import) = last.filter(|last| last.state == ImportState::Running) else { return Ok(()) };
        let (state, problem, odd) = match self.import(&import, stop).await {
            Ok(Some(odd)) => (ImportState::Done, None, odd),
            // Goes on after the next start.
            Ok(None) => return Ok(()),
            Err(error) => {
                tracing::warn!("the import stopped: {error}");
                (ImportState::Failed, Some(error.message().to_owned()), Vec::new())
            }
        };
        let end = move |tx: &mut Tx<'_>| {
            let now_ms = tx.now().as_millisecond();
            importer_store::end(tx.connection(), state, problem.as_deref(), &shortened(odd), now_ms)?;
            tell(tx, None)
        };
        self.store.write(end).await
    }

    /// Returns what could not be imported, or nothing if it was told to stop.
    async fn import(&self, import: &Import, stop: &CancellationToken) -> Result<Option<Vec<Odd>>> {
        let new = NewImport { folder: import.folder.clone(), machine: import.machine };
        let Ready { database, earlier, plan, tasks, found, known } =
            prepare(&self.store, &self.hosts, &self.copies, &new).await?;
        let is_new = |kind: Kind, id: &str| known.get(&kind).is_none_or(|known| !known.contains_key(id));
        let repositories = plan.repositories.into_iter().filter(|one| is_new(Kind::Repository, &one.id));
        let agents = plan.agents.into_iter().filter(|one| is_new(Kind::Agent, &one.id));
        let tasks = tasks.into_iter().filter(|one| is_new(Kind::Task, &one.id));
        let things: Vec<_> = (repositories.map(Thing::Repository))
            .chain(agents.map(Thing::Agent))
            .chain(tasks.map(Thing::Task))
            .collect();
        let total = u64::try_from(things.len())?;
        self.store.write(move |tx| importer_store::set_total(tx.connection(), total)).await?;
        let mut odd = Vec::new();
        for thing in things {
            if stop.is_cancelled() {
                return Ok(None);
            }
            let name = thing.name().to_owned();
            // One that can't be imported doesn't stop the others. It is tried again with the next import.
            match self.one(new.machine, &database, thing).await {
                Ok(None) => {}
                Ok(Some(problem)) => odd.push(Odd::new(name, problem)),
                Err(error) => {
                    tracing::warn!("something was not imported: {error}");
                    odd.push(Odd::new(name, format!("It wasn't imported: {}", error.message())));
                    self.store.write(count).await?;
                }
            }
        }
        if is_new(Kind::Settings, "all") {
            let harness = found.default_harness;
            self.store.write(move |tx| importer_steps::settings(tx, &earlier, harness)).await?;
        }
        Ok(Some(odd))
    }

    /// Returns what the user should know about it.
    async fn one(
        &self,
        machine: MachineId,
        database: &EarlierDatabase,
        thing: Thing,
    ) -> Result<Option<&'static str>> {
        match thing {
            Thing::Repository(one) => {
                self.save(move |tx| importer_steps::repository(tx, machine, &one)).await?;
            }
            Thing::Task(one) => self.save(move |tx| importer_steps::task(tx, &one)).await?,
            Thing::Agent(agent) => {
                let id = agent.id.clone();
                let read = move |connection: &_| {
                    Ok((earlier::messages(connection, &id)?, earlier::context(connection, &id)?))
                };
                let (messages, context) = database.read(read).await?;
                let new = Conversation { agent, messages, context };
                let hosts = self.hosts.clone();
                let moved = move |tx: &mut Tx<'_>| importer_steps::conversation(tx, machine, &hosts, new);
                if self.save(moved).await? {
                    return Ok(Some(
                        "Another worker uses its folder now. It gets a new one with its first message.",
                    ));
                }
            }
        }
        Ok(None)
    }

    /// Saves one thing and counts it, both or neither.
    async fn save<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Tx<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let save = move |tx: &mut Tx<'_>| {
            let made = work(tx)?;
            count(tx)?;
            Ok(made)
        };
        self.store.write(save).await
    }
}

fn count(tx: &mut Tx<'_>) -> Result<()> {
    importer_store::count_one(tx.connection())?;
    let now = importer_store::import(tx.connection())?;
    if now.is_some_and(|now| is_news(now.done, now.total)) { tell(tx, None) } else { Ok(()) }
}
