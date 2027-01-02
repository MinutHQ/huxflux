use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use huxflux_kernel::{Error, ErrorKind, Result, WorkspaceId};
use huxflux_protocol::{Control, Screen, ScreenPlace, ScreenState, UseScreen, WatchScreen};
use tokio::time::sleep;

use crate::live_session::{LONGEST_WAIT, Session};

/// How many views there can be on one machine, because they share its connection with the work of all agents.
pub const AT_ONCE: usize = 4;

/// The screens on this machine, by workspace.
#[derive(Clone, Default)]
pub struct Screens(Arc<Mutex<HashMap<WorkspaceId, Weak<Session>>>>);

impl Screens {
    /// It is gone when the last copy of the result is dropped. A newer one takes the place of an older one.
    pub fn open(&self, workspace: WorkspaceId, reason: &str) -> Arc<Session> {
        let session = Arc::new(Session::new(reason));
        self.all().insert(workspace, Arc::downgrade(&session));
        session
    }

    pub async fn watch(&self, WatchScreen { place, after, wait_ms }: WatchScreen) -> Result<Screen> {
        let wait = Duration::from_millis(wait_ms).min(LONGEST_WAIT);
        let mut session = self.arrive(place)?;
        if session.is_none() && after == Some(0) {
            sleep(wait).await;
            session = self.arrive(place)?;
        }
        match session {
            Some(session) => Ok(session.watch(place.client, after, wait).await),
            None => Ok(Screen {
                number: 0,
                state: ScreenState::Stopped,
                reason: Some("The agent has no browser open.".into()),
                address: None,
                action: None,
                dialog: None,
                control: Control::Agent,
                picture: None,
            }),
        }
    }

    /// Of the newest one there.
    pub fn is_open(&self, workspace: WorkspaceId) -> bool {
        self.find(workspace).is_some_and(|session| *session.is_open().borrow())
    }

    pub fn take(&self, place: ScreenPlace) -> Result<()> {
        self.arrive(place)?.ok_or_else(not_open)?.take(place.client)
    }

    pub fn leave(&self, place: ScreenPlace) {
        if let Some(session) = self.find(place.workspace) {
            session.leave(place.client);
        }
    }

    pub async fn send(&self, UseScreen { place, inputs }: UseScreen) -> Result<()> {
        self.arrive(place)?.ok_or_else(not_open)?.send(place.client, inputs).await
    }

    /// Counts whoever asks as a viewer, if there is still room.
    fn arrive(&self, ScreenPlace { workspace, client }: ScreenPlace) -> Result<Option<Arc<Session>>> {
        let all = self.all();
        let Some(session) = all.get(&workspace).and_then(Weak::upgrade) else { return Ok(None) };
        if !session.is_viewer(client) {
            let viewers = all.values().filter_map(Weak::upgrade).map(|session| session.viewers().len());
            if viewers.sum::<usize>() >= AT_ONCE {
                let text = "Too many screens of this machine are being watched. Close one first.";
                return Err(Error::new(ErrorKind::Limited, "too_many_viewers", text));
            }
        }
        session.heard_of(client);
        Ok(Some(session))
    }

    fn find(&self, workspace: WorkspaceId) -> Option<Arc<Session>> {
        self.all().get(&workspace).and_then(Weak::upgrade)
    }

    fn all(&self) -> MutexGuard<'_, HashMap<WorkspaceId, Weak<Session>>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, session| session.strong_count() > 0);
        all
    }
}

fn not_open() -> Error {
    Error::conflict("screen_not_ready", "There is nothing to control now.")
}
