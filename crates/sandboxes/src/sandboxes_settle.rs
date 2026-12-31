//! One look at all sandboxes of a kind, and what follows from it.

use std::{collections::BTreeMap, sync::Arc};

use huxflux_kernel::{Result, SandboxId, Token};
use huxflux_machines::{Machine, create_machine_code, machines, renew_token, waits_for_runner};
use huxflux_protocol::Ability;
use huxflux_store::{NewEvent, Store, Tx};
use rusqlite::Connection;

use crate::{
    sandboxes_kind::{Blueprint, Door, Found, SandboxKind, Surroundings, WayHome},
    sandboxes_leave::Work,
    sandboxes_model::{MINUTE, Sandbox, Stage},
    sandboxes_queries::{blueprint, sandboxes, save},
    sandboxes_steps::{Applied, Failed, Run, Step, Wanted, steps},
    sandboxes_store,
    sandboxes_unknown::{remember_deleted, settle_unknown},
};

/// How long a runner can be away before the user hears about it.
const SILENCE: i64 = 5 * MINUTE;
const MAY_COST: &str = "It may still run and cost money.";

pub(crate) struct Settling {
    store: Store,
    kind: Arc<dyn SandboxKind>,
    around: Arc<dyn Surroundings>,
    work: Work,
    /// Those whose work can be saved at this end.
    safe: BTreeMap<SandboxId, Option<i64>>,
    applied: BTreeMap<SandboxId, Applied>,
    failed: Failed,
}

/// What is known about one of them.
struct Known {
    one: Sandbox,
    blueprint: Result<Blueprint>,
    machine: Option<Machine>,
    /// Nothing was heard from its latest runner yet.
    never_connected: bool,
}

/// What a look found out.
struct Seen {
    is_running: bool,
    problem: Problem,
}

enum Problem {
    /// The one that is already known, if any.
    Same,
    Now(Option<String>),
}

impl Seen {
    fn new(is_running: bool, problem: Option<String>) -> Self {
        Self { is_running, problem: Problem::Now(problem) }
    }

    fn same(is_running: bool) -> Self {
        Self { is_running, problem: Problem::Same }
    }
}

/// Tells the user about sandboxes whose kind this hub doesn't have now, because nobody looks after those.
pub(crate) async fn report_unknown(store: &Store, kinds: &[Arc<dyn SandboxKind>]) -> Result<()> {
    let known: Vec<String> = kinds.iter().map(|kind| kind.name().to_owned()).collect();
    let all = store.read(sandboxes).await?;
    for one in all.into_iter().filter(|one| !known.contains(&one.kind)) {
        let why = format!("The plugin that made this sandbox isn't there or is off. {MAY_COST} Turn it on.");
        let seen = Seen::new(one.is_running, Some(why));
        report(store, one, seen, None).await?;
    }
    Ok(())
}

impl Settling {
    pub(crate) fn new(store: Store, kind: Arc<dyn SandboxKind>, around: Arc<dyn Surroundings>) -> Self {
        let work = Work { store: store.clone(), around: Arc::clone(&around) };
        let (safe, applied) = (BTreeMap::new(), BTreeMap::new());
        Self { store, kind, around, work, safe, applied, failed: Failed::default() }
    }

    /// Because the user changed something.
    pub(crate) fn try_at_once(&mut self) {
        self.failed = Failed::default();
    }

    /// Whether there is any that it has to look after.
    pub(crate) async fn settle(&mut self) -> Result<bool> {
        self.pass_time().await?;
        let mine = self.known().await?;
        let has_any = !mine.is_empty();
        if !has_any && self.kind.check().await.is_err() {
            return Ok(false);
        }
        let found = match self.kind.list().await {
            Ok(found) => found,
            Err(error) => {
                let why = self.kind.check().await.err().unwrap_or_else(|| error.message().to_owned());
                self.unseen(mine, &why).await?;
                return Ok(has_any);
            }
        };
        let mine = if self.look_at_work(&mine, &found).await? { self.known().await? } else { mine };
        let wanted: BTreeMap<_, _> = mine.iter().map(|known| (known.one.id, known.wanted())).collect();
        let steps = steps(&wanted, &found, &self.applied, self.now());
        let unknown = found.iter().filter(|found| !wanted.contains_key(&found.id)).copied().collect();
        settle_unknown(&self.store, self.kind.as_ref(), unknown).await?;
        for known in mine {
            let there = found.iter().find(|found| found.id == known.one.id);
            let step = steps.get(&known.one.id).copied();
            if known.one.stage == Stage::Removed {
                self.remove(known.one, there.is_some()).await?;
                continue;
            }
            let one = known.one.clone();
            let seen = self.take(step, known, there.is_some_and(|found| found.is_running)).await?;
            report(&self.store, one, seen, there.and_then(|found| found.since_ms)).await?;
        }
        Ok(has_any)
    }

    /// Returns whether one was let go.
    async fn look_at_work(&mut self, mine: &[Known], found: &[Found]) -> Result<bool> {
        let mut has_changed = false;
        for Known { one, .. } in mine {
            let is_running = found.iter().any(|found| found.id == one.id && found.is_running);
            if one.stage == Stage::Leaving {
                self.work.leave(one, is_running).await?;
                has_changed = true;
            }
            let is_checked = self.safe.get(&one.id) == Some(&one.ends_at_ms);
            let ends = one.stage == Stage::Ending && !self.kind.abilities().can(Ability::KeptFiles);
            if ends && is_running && !is_checked && self.work.check(one).await? {
                self.safe.insert(one.id, one.ends_at_ms);
            }
        }
        Ok(has_changed)
    }

    fn now(&self) -> i64 {
        self.store.clock.now().as_millisecond()
    }

    /// Ends those whose time is over, and warns before.
    async fn pass_time(&self) -> Result<()> {
        let (now, name) = (self.now(), self.kind.name().to_owned());
        let mine = move |connection: &Connection| {
            Ok(sandboxes(connection)?.into_iter().filter(|one| one.kind == name).collect::<Vec<_>>())
        };
        for one in self.store.read(mine).await? {
            let then = one.clone().at(now);
            if then == one {
                continue;
            }
            let kind = if then.stage == Stage::Over { "sandbox.ended" } else { "sandbox.ending" };
            let changed = self.store.write(move |tx| {
                let current = sandboxes_store::find(tx.connection(), one.id)?;
                // The user may have given it more time since.
                if current.as_ref() == Some(&one) {
                    save(tx, kind, None, &then).map(|()| true)
                } else {
                    Ok(false)
                }
            });
            if changed.await? && kind == "sandbox.ending" {
                tracing::info!("the time of a sandbox is almost over");
            }
        }
        Ok(())
    }

    async fn known(&self) -> Result<Vec<Known>> {
        let kind = Arc::clone(&self.kind);
        let read = move |connection: &Connection| {
            let mut machines = machines(connection)?;
            let all = sandboxes(connection)?.into_iter().filter(|one| one.kind == kind.name());
            all.map(|one| {
                let machine = machines.iter().position(|machine| machine.id == one.machine);
                Ok(Known {
                    blueprint: blueprint(connection, kind.as_ref(), one.clone()),
                    machine: machine.map(|at| machines.swap_remove(at)),
                    never_connected: waits_for_runner(connection, one.machine)?,
                    one,
                })
            })
            .collect()
        };
        self.store.read(read).await
    }

    /// Nobody can say what there is, so nothing is started or deleted.
    async fn unseen(&self, mine: Vec<Known>, why: &str) -> Result<()> {
        let is_away = self.kind.abilities().is_away();
        for Known { one, .. } in mine {
            // It costs nothing. What is left of it is deleted once the kind works again.
            if one.stage == Stage::Removed && !is_away {
                self.forget(one).await?;
                continue;
            }
            if !(one.is_wanted || one.stage == Stage::Removed || is_away && one.is_running) {
                continue;
            }
            let why = if is_away { format!("{why} {MAY_COST}") } else { why.to_owned() };
            let is_running = is_away && one.is_running;
            report(&self.store, one, Seen::new(is_running, Some(why)), None).await?;
        }
        Ok(())
    }

    async fn remove(&mut self, one: Sandbox, is_there: bool) -> Result<()> {
        self.applied.remove(&one.id);
        // Also if it isn't listed, because it can have left files.
        if let Err(error) = self.kind.remove(one.id).await {
            let more = if self.kind.abilities().is_away() { MAY_COST } else { "" };
            let why = format!("Deleting it failed. {} {more}", error.message());
            return report(&self.store, one, Seen::new(is_there, Some(why.trim().to_owned())), None).await;
        }
        self.forget(one).await
    }

    async fn forget(&self, Sandbox { id, kind, .. }: Sandbox) -> Result<()> {
        self.store
            .write(move |tx| {
                sandboxes_store::remove(tx.connection(), id)?;
                remember_deleted(tx, id, kind)?;
                let data = serde_json::json!({ "id": id });
                tx.publish(NewEvent {
                    topic: crate::TOPIC.into(),
                    kind: "sandbox.removed",
                    actor: None,
                    data,
                })
            })
            .await
    }

    async fn take(&mut self, step: Option<Step>, known: Known, is_running: bool) -> Result<Seen> {
        let is_lost = is_running && known.is_silent(self.now());
        let Known { one, blueprint, .. } = known;
        Ok(match (step, blueprint) {
            (Some(Step::Start { is_new }), Ok(blueprint)) => {
                if self.failed.is_waiting(one.id, self.now()) {
                    return Ok(Seen::same(is_running));
                }
                self.start(one, blueprint, is_new, is_running).await?
            }
            (Some(Step::Stop), blueprint) => {
                self.applied.remove(&one.id);
                let why = blueprint.err().filter(|_| one.is_wanted).map(|error| error.message().to_owned());
                self.stop(one, why).await
            }
            (_, Err(error)) if one.is_wanted => Seen::new(is_running, Some(error.message().to_owned())),
            _ if is_lost => {
                let why = "It runs, but its runner lost the hub. Its agents go on. If it doesn't come back, stop \
                           the sandbox and start it again.";
                Seen::new(true, Some(why.to_owned()))
            }
            _ => Seen::new(is_running, None),
        })
    }

    async fn start(
        &mut self,
        one: Sandbox,
        mut blueprint: Blueprint,
        is_new: bool,
        is_running: bool,
    ) -> Result<Seen> {
        self.applied.remove(&one.id);
        let is_away = self.kind.abilities().is_away();
        let door = if is_away { Some(self.around.door(one.machine).await) } else { None };
        let door = match door.transpose() {
            Ok(door) => door,
            Err(why) => return Ok(Seen::new(is_running, Some(why))),
        };
        let now = self.now();
        let allowed = self.store.write(move |tx| allow(tx, &one, is_new, door, now)).await?;
        // The user changed it in the meantime.
        let Some(allowed) = allowed else { return Ok(Seen::same(is_running)) };
        (blueprint.token, blueprint.home, blueprint.ends_at_ms) =
            (allowed.token, allowed.home, allowed.ends_at_ms);
        let id = blueprint.id;
        match self.kind.start(&blueprint).await {
            Ok(()) => {
                self.failed.clear(id);
                let run = Run { limits: blueprint.limits, ends_at_ms: allowed.ends_at_ms };
                self.applied.insert(id, Applied { run, at_ms: self.now() });
                Ok(Seen::new(true, None))
            }
            Err(error) => {
                if is_away {
                    self.failed.add(id, self.now());
                }
                Ok(Seen::new(is_running, Some(error.message().to_owned())))
            }
        }
    }

    async fn stop(&self, one: Sandbox, why: Option<String>) -> Seen {
        let is_ready = if self.kind.abilities().can(Ability::KeptFiles) {
            self.work.look(&one).await
        } else {
            self.work.save(&one).await
        };
        if let Err(error) = is_ready {
            // It ends by itself at the end of its time, so waiting can't cost more than the user allowed.
            let is_early = one.stage != Stage::Over
                && one.ends_at_ms.is_none_or(|end| self.now() < end)
                && why.is_none();
            if is_early {
                let text = format!(
                    "It still runs, because its work could not be saved: {} Save the work, or delete the \
                     sandbox with it.",
                    error.message()
                );
                return Seen::new(true, Some(text));
            }
            self.work.lose(&one, &error).await.ok();
        }
        let stopped = self.kind.stop(one.id).await;
        Seen::new(stopped.is_err(), stopped.err().map(|error| error.message().to_owned()).or(why))
    }
}

struct Allowed {
    token: Option<Token>,
    home: Option<WayHome>,
    ends_at_ms: Option<i64>,
}

/// Saves the end of its time before it is asked for, so that no crash or failure adds to it.
fn allow(
    tx: &mut Tx<'_>,
    seen: &Sandbox,
    is_new: bool,
    door: Option<Door>,
    now: i64,
) -> Result<Option<Allowed>> {
    let current = sandboxes_store::find(tx.connection(), seen.id)?;
    let Some(one) = current.filter(|one| one.is_wanted && one.ends_at_ms == seen.ends_at_ms) else {
        return Ok(None);
    };
    let one = Sandbox { is_saved: false, ..one.with_end(now) };
    if one != *seen {
        save(tx, "sandbox.checked", None, &one)?;
    }
    let ends_at_ms = one.ends_at_ms;
    let Some(hub) = door else {
        let token = if is_new { Some(renew_token(tx, one.machine)?) } else { None };
        return Ok(Some(Allowed { token, home: None, ends_at_ms }));
    };
    let code = if is_new { Some(create_machine_code(tx, one.machine)?) } else { None };
    Ok(Some(Allowed { token: None, home: Some(WayHome { hub, code }), ends_at_ms }))
}

impl Known {
    fn wanted(&self) -> Wanted {
        let one = &self.one;
        // Without its limits, one may not run at all.
        let blueprint = self.blueprint.as_ref().ok().filter(|_| one.is_wanted);
        let run = blueprint.map(|known| Run { limits: known.limits.clone(), ends_at_ms: known.ends_at_ms });
        Wanted { run, never_connected: self.never_connected }
    }

    fn is_silent(&self, now: i64) -> bool {
        self.machine.as_ref().is_some_and(|machine| {
            !machine.connected
                && machine.last_seen_at_ms.or(self.one.since_ms).is_some_and(|at| now - at > SILENCE)
        })
    }
}

/// The user may have changed or removed it since.
async fn report(store: &Store, before: Sandbox, seen: Seen, since_ms: Option<i64>) -> Result<()> {
    let id = before.id;
    let work = move |tx: &mut Tx<'_>| {
        let Some(now) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
        let since = now.since_ms.filter(|_| now.is_running).or(Some(tx.now().as_millisecond()));
        let changed = Sandbox {
            is_running: seen.is_running,
            problem: match seen.problem {
                Problem::Same => now.problem.clone(),
                Problem::Now(problem) => problem,
            },
            since_ms: since_ms.or(since).filter(|_| seen.is_running),
            ..now.clone()
        };
        if changed == now { Ok(()) } else { save(tx, "sandbox.checked", None, &changed) }
    };
    store.write(work).await
}
