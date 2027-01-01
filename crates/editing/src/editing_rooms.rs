//! Who has which document open, and what they hear. Only in memory: after a restart of the hub everybody comes back.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use huxflux_artifacts::Visitor;
use huxflux_kernel::{ArtifactId, Error, ErrorKind, Result};
use tokio::sync::broadcast;

use crate::{
    editing_limits::{Allowance, MOST_OPEN, MOST_PEOPLE},
    editing_model::{Editor, News, not_open},
    editing_open::Open,
};

/// Whoever is this far behind connects again.
const WAITING: usize = 1024;

/// One connection of an editor. It gets a new number each time.
#[derive(Clone, Debug)]
pub(crate) struct Present {
    pub(crate) connection: u64,
    pub(crate) editor: u64,
    pub(crate) holder: String,
    pub(crate) visitor: Visitor,
    pub(crate) shown: Editor,
    pub(crate) allowance: Allowance,
}

#[derive(Clone, Debug)]
pub(crate) struct Note {
    pub(crate) to: To,
    pub(crate) news: News,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    All,
    /// Everybody except for the one who did it.
    Others(u64),
    /// This connection.
    Only(u64),
}

pub(crate) struct Room {
    /// Missing until it is needed again.
    open: Option<Open>,
    pub(crate) people: Vec<Present>,
    news: broadcast::Sender<Note>,
    pub(crate) left_at_ms: Option<i64>,
    /// After a version couldn't be saved.
    pub(crate) not_before_ms: i64,
}

impl Room {
    fn new() -> Self {
        let news = broadcast::Sender::new(WAITING);
        Self { open: None, people: Vec::new(), news, left_at_ms: None, not_before_ms: 0 }
    }

    /// Fails only if nobody is there.
    pub(crate) fn tell(&self, to: To, news: News) {
        self.news.send(Note { to, news }).ok();
    }

    pub(crate) fn tell_people(&self) {
        self.tell(To::All, News::People { people: self.shown() });
    }

    pub(crate) fn shown(&self) -> Vec<Editor> {
        self.people.iter().map(|present| present.shown.clone()).collect()
    }

    /// Ends these connections.
    pub(crate) fn end(&mut self, now_ms: i64, news: &News, is_meant: impl Fn(&Present) -> bool) {
        let (gone, left) = std::mem::take(&mut self.people).into_iter().partition(is_meant);
        self.people = left;
        let gone: Vec<Present> = gone;
        for present in &gone {
            self.tell(To::Only(present.connection), news.clone());
        }
        if !gone.is_empty() {
            self.tell_people();
            self.left_at_ms = self.people.is_empty().then_some(now_ms);
        }
    }
}

#[derive(Default)]
pub(crate) struct Rooms(Mutex<HashMap<ArtifactId, Room>>);

impl Rooms {
    /// Never held while something waits. What a panic leaves behind can still be used.
    fn lock(&self) -> MutexGuard<'_, HashMap<ArtifactId, Room>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn within<T>(&self, artifact: ArtifactId, work: impl FnOnce(&mut Room) -> T) -> Option<T> {
        self.lock().get_mut(&artifact).map(work)
    }

    /// Removes it, so that it is read from the database again if it isn't put back.
    pub(crate) fn take(&self, artifact: ArtifactId) -> Option<Open> {
        self.within(artifact, |room| room.open.take()).flatten()
    }

    pub(crate) fn put(&self, open: Open) {
        let artifact = open.artifact;
        self.lock().entry(artifact).or_insert_with(Room::new).open = Some(open);
    }

    pub(crate) fn enter(
        &self,
        artifact: ArtifactId,
        new: Present,
        now_ms: i64,
    ) -> Result<broadcast::Receiver<Note>> {
        let full = |text| Err(Error::new(ErrorKind::Limited, "too_many_editors", text));
        let mut rooms = self.lock();
        if rooms.len() >= MOST_OPEN && !rooms.contains_key(&artifact) {
            return full("Too many documents are open. Close one of them.");
        }
        let room = rooms.entry(artifact).or_insert_with(Room::new);
        // The connection that it had before may not have noticed yet that it is lost.
        let ended = News::Closed {
            code: "replaced".into(),
            message: "This editor is connected again.".into(),
            again: false,
        };
        room.end(now_ms, &ended, |present| present.editor == new.editor);
        if room.people.len() >= MOST_PEOPLE {
            return full("Too many have this document open.");
        }
        let hears = room.news.subscribe();
        room.people.push(new);
        room.left_at_ms = None;
        room.tell_people();
        Ok(hears)
    }

    /// Whether this editor is here, and may send this much now.
    pub(crate) fn check(
        &self,
        artifact: ArtifactId,
        holder: &str,
        editor: u64,
        bytes: usize,
        now_ms: i64,
    ) -> Result<()> {
        let check = |room: &mut Room| {
            let is_meant = |one: &&mut Present| one.editor == editor && one.holder == holder;
            let present = room.people.iter_mut().find(is_meant).ok_or_else(not_open)?;
            if present.allowance.take(bytes, now_ms) {
                return Ok(());
            }
            Err(Error::new(ErrorKind::Limited, "too_fast", "Wait a moment before you send more."))
        };
        self.within(artifact, check).unwrap_or_else(|| Err(not_open()))
    }

    pub(crate) fn has_people(&self, artifact: ArtifactId) -> bool {
        self.within(artifact, |room| !room.people.is_empty()).unwrap_or(false)
    }

    pub(crate) fn unsaved(&self, artifact: ArtifactId) -> usize {
        self.within(artifact, |room| room.open.as_ref().map_or(0, |open| open.unsaved)).unwrap_or(0)
    }

    /// Also if nobody is there.
    pub(crate) fn wait_until(&self, artifact: ArtifactId, ms: i64) {
        self.lock().entry(artifact).or_insert_with(Room::new).not_before_ms = ms;
    }

    pub(crate) fn artifacts(&self) -> Vec<ArtifactId> {
        self.lock().keys().copied().collect()
    }

    /// Frees what nobody uses.
    pub(crate) fn tidy(&self, unsaved: &[ArtifactId]) {
        self.lock().retain(|artifact, room| !room.people.is_empty() || unsaved.contains(artifact));
    }
}
