//! One screen: its newest picture, who watches it and who controls it. Older pictures are never kept.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use huxflux_kernel::{ClientId, Error, Result};
use huxflux_protocol::{Control, Picture, Screen, ScreenDialog, ScreenInput, ScreenState};
use jiff::Timestamp;
use tokio::{
    sync::{Mutex as Lock, MutexGuard as LockGuard, mpsc, oneshot, watch},
    time::{Instant, sleep_until, timeout, timeout_at},
};

/// A client asks again at least this often, so one that disappeared is noticed.
pub const LONGEST_WAIT: Duration = Duration::from_secs(5);
/// Since a client last asked for a picture. After that, nothing is sent for it.
pub const VIEWER_LASTS: Duration = Duration::from_secs(10);
/// Since a client with control was last heard of. Long enough to look up a password in another app of a phone.
pub const CONTROL_LASTS: Duration = Duration::from_mins(1);
/// How long inputs wait for the agent's last command, or for the screen itself.
const INPUT_WAITS: Duration = Duration::from_secs(5);

struct Now {
    /// Changes with everything that a client can see. A new session starts where no other one was.
    number: u64,
    state: ScreenState,
    reason: Option<String>,
    address: Option<String>,
    action: Option<String>,
    dialog: Option<ScreenDialog>,
    picture: Option<(u64, Arc<Picture>)>,
    holder: Option<Holder>,
    /// When a user last had control.
    held: Option<Instant>,
    /// A user had control since the agent last heard of it.
    was_used: bool,
}

#[derive(Clone, Copy)]
struct Holder {
    client: ClientId,
    until: Instant,
}

/// What one client sent. `sent` tells it that everything was passed on.
pub struct Inputs {
    pub inputs: Vec<ScreenInput>,
    sent: oneshot::Sender<Result<()>>,
}

impl Inputs {
    pub fn sent(self) {
        self.sent.send(Ok(())).ok();
    }

    pub fn refused(self, why: Error) {
        self.sent.send(Err(why)).ok();
    }

    /// The client was told that it failed, so doing it now would be a surprise.
    pub fn is_too_late(&self) -> bool {
        self.sent.is_closed()
    }
}

/// The agent may act while this exists, and no user can.
pub struct Turn<'a> {
    _acting: LockGuard<'a, ()>,
    /// A user had control since the agent's last turn, so what the agent knows can be wrong.
    pub was_used: bool,
}

pub struct Session {
    now: watch::Sender<Now>,
    is_open: watch::Sender<bool>,
    viewers: Mutex<HashMap<ClientId, Instant>>,
    /// When somebody last watched or used it.
    seen: watch::Sender<Option<Instant>>,
    /// Held by whoever acts, so the user and the agent never do at once.
    acting: Lock<()>,
    inputs: mpsc::Sender<Inputs>,
    received: Lock<mpsc::Receiver<Inputs>>,
}

impl Session {
    pub fn new(reason: &str) -> Self {
        let now = Now {
            number: Timestamp::now().as_millisecond().unsigned_abs(),
            state: ScreenState::Stopped,
            reason: Some(reason.into()),
            address: None,
            action: None,
            dialog: None,
            picture: None,
            holder: None,
            held: None,
            was_used: false,
        };
        let (inputs, received) = mpsc::channel(1);
        Self {
            now: watch::Sender::new(now),
            is_open: watch::Sender::new(false),
            viewers: Mutex::default(),
            seen: watch::Sender::new(None),
            acting: Lock::default(),
            inputs,
            received: Lock::new(received),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Now)) {
        self.now.send_modify(|now| {
            now.number += 1;
            change(now);
        });
    }

    // What the screen says.

    pub fn starts(&self) {
        self.change(|now| (now.state, now.reason) = (ScreenState::Starting, None));
    }

    pub fn runs(&self) {
        self.change(|now| (now.state, now.reason) = (ScreenState::Running, None));
        self.is_open.send_replace(true);
    }

    /// Whether there is anything to see, also for who doesn't watch. It ends with the session.
    pub fn is_open(&self) -> watch::Receiver<bool> {
        self.is_open.subscribe()
    }

    /// The agent can still use it, but nobody can see it.
    pub fn cannot_be_shown(&self, why: &str) {
        self.change(|now| {
            (now.state, now.reason, now.picture) = (ScreenState::Failed, Some(why.into()), None);
        });
    }

    /// Whoever had control has nothing to control any more.
    pub fn stops(&self, state: ScreenState, why: &str) {
        self.change(|now| {
            (now.state, now.reason) = (state, Some(why.into()));
            (now.address, now.picture, now.holder, now.was_used) = (None, None, None, false);
            now.dialog = None;
        });
        self.is_open.send_replace(false);
    }

    pub fn shows(&self, picture: Picture) {
        self.change(|now| now.picture = Some((now.number, Arc::new(picture))));
    }

    pub fn is_at(&self, address: String) {
        if self.now.borrow().address.as_ref() != Some(&address) {
            self.change(|now| now.address = Some(address));
        }
    }

    pub fn asks(&self, dialog: Option<ScreenDialog>) {
        if self.now.borrow().dialog != dialog {
            self.change(|now| now.dialog = dialog);
        }
    }

    /// Without anything that was typed.
    pub fn agent_did(&self, action: String) {
        self.change(|now| now.action = Some(action));
    }

    /// Somebody wants to see it. Until then, taking pictures would be for nothing.
    pub async fn until_watched(&self) {
        let is_fresh = |seen: &Option<Instant>| seen.is_some_and(|seen| seen.elapsed() < VIEWER_LASTS);
        self.seen.subscribe().wait_for(is_fresh).await.ok();
    }

    pub async fn until_left(&self) {
        loop {
            let seen = *self.seen.borrow();
            match seen.map(|seen| seen + VIEWER_LASTS).filter(|until| *until > Instant::now()) {
                Some(until) => sleep_until(until).await,
                None => return,
            }
        }
    }

    pub async fn next_inputs(&self) -> Option<Inputs> {
        self.received.lock().await.recv().await
    }

    pub async fn until_held(&self) {
        self.now.subscribe().wait_for(|now| now.holder.is_some_and(|holder| holder.is_there())).await.ok();
    }

    pub fn is_held(&self) -> bool {
        self.now.borrow().holder.is_some_and(|holder| holder.is_there())
    }

    /// When a user last had control.
    pub fn last_held(&self) -> Option<Instant> {
        self.now.borrow().held
    }

    // What the agent does.

    /// Waits while a user has control, but not for long.
    pub async fn agents_turn(&self, patience: Duration) -> Result<Turn<'_>> {
        let end = Instant::now() + patience;
        let mut changes = self.now.subscribe();
        loop {
            let holder = changes.borrow_and_update().holder;
            let Some(holder) = holder.filter(Holder::is_there) else {
                let acting = self.acting.lock().await;
                // Somebody can have taken it meanwhile.
                if self.is_held() {
                    continue;
                }
                let mut was_used = false;
                self.now.send_if_modified(|now| {
                    was_used = std::mem::take(&mut now.was_used);
                    false
                });
                return Ok(Turn { _acting: acting, was_used });
            };
            if Instant::now() >= end {
                let text =
                    "The user is using it now. Nothing was done. Do something else, or try again later.";
                return Err(Error::conflict("used_by_user", text));
            }
            timeout_at(end.min(holder.until), changes.changed()).await.ok();
        }
    }

    // What clients do.

    pub(crate) fn is_viewer(&self, client: ClientId) -> bool {
        self.viewers().contains_key(&client)
    }

    /// Those that asked for a picture not long ago.
    pub(crate) fn viewers(&self) -> MutexGuard<'_, HashMap<ClientId, Instant>> {
        let mut viewers = self.viewers.lock().unwrap_or_else(PoisonError::into_inner);
        viewers.retain(|_, seen| seen.elapsed() < VIEWER_LASTS);
        viewers
    }

    pub(crate) fn heard_of(&self, client: ClientId) {
        let now = Instant::now();
        self.viewers().insert(client, now);
        self.seen.send_replace(Some(now));
        self.now.send_if_modified(|state| {
            if let Some(holder) =
                state.holder.as_mut().filter(|holder| holder.is_there() && holder.is(client))
            {
                holder.until = now + CONTROL_LASTS;
                state.held = Some(now);
            }
            false
        });
    }

    pub(crate) async fn watch(&self, client: ClientId, after: Option<u64>, wait: Duration) -> Screen {
        let mut changes = self.now.subscribe();
        if let Some(after) = after {
            timeout(wait.min(LONGEST_WAIT), changes.wait_for(|now| now.number != after)).await.ok();
        }
        let now = changes.borrow();
        let known = after.filter(|after| *after <= now.number).unwrap_or(0);
        let picture = now.picture.as_ref().filter(|(number, _)| *number > known);
        Screen {
            number: now.number,
            state: now.state,
            reason: now.reason.clone(),
            address: now.address.clone(),
            action: now.action.clone(),
            dialog: now.dialog.clone(),
            control: match now.holder.filter(Holder::is_there) {
                None => Control::Agent,
                Some(holder) if holder.client == client => Control::You,
                Some(_) => Control::AnotherClient,
            },
            picture: picture.map(|(_, picture)| Picture::clone(picture)),
        }
    }

    /// Always possible, also if another client has control. From here on, the agent begins nothing.
    pub(crate) fn take(&self, client: ClientId) -> Result<()> {
        let now = Instant::now();
        let mut is_there = false;
        self.now.send_if_modified(|state| {
            is_there = state.state == ScreenState::Running;
            if is_there {
                state.number += 1;
                state.holder = Some(Holder { client, until: now + CONTROL_LASTS });
                (state.held, state.was_used) = (Some(now), true);
            }
            is_there
        });
        if is_there { Ok(()) } else { Err(nothing_there()) }
    }

    /// Does nothing if another client has control by now.
    pub(crate) fn leave(&self, client: ClientId) {
        self.now.send_if_modified(|now| {
            let had_it = now.holder.is_some_and(|holder| holder.is(client));
            if had_it {
                now.number += 1;
                now.holder = None;
            }
            had_it
        });
    }

    pub(crate) async fn send(&self, client: ClientId, inputs: Vec<ScreenInput>) -> Result<()> {
        self.check(client)?;
        let end = Instant::now() + INPUT_WAITS;
        let busy =
            |_| Error::conflict("screen_busy", "The agent's last command is still running. Try again.");
        let _acting = timeout_at(end, self.acting.lock()).await.map_err(busy)?;
        self.check(client)?;
        let (sent, done) = oneshot::channel();
        let pass_on = async {
            self.inputs.send(Inputs { inputs, sent }).await.map_err(|_| nothing_there())?;
            done.await.map_err(|_| nothing_there())?
        };
        timeout_at(end, pass_on).await.map_err(|_| nothing_there())?
    }

    fn check(&self, client: ClientId) -> Result<()> {
        let now = self.now.borrow();
        if now.holder.is_some_and(|holder| holder.is_there() && holder.is(client)) {
            return Ok(());
        }
        Err(Error::conflict("not_in_control", "You don't have control of it now. Take it first."))
    }
}

impl Holder {
    fn is_there(&self) -> bool {
        self.until > Instant::now()
    }

    fn is(&self, client: ClientId) -> bool {
        self.client == client
    }
}

fn nothing_there() -> Error {
    Error::conflict("screen_not_ready", "There is nothing to control now.")
}
