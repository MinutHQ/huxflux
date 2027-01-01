use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_artifacts::Visitor;
use huxflux_files::Files;
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_protocol::Event;
use huxflux_store::{Store, Tx};
use tokio::sync::broadcast;

use crate::{
    commands::{
        change_document::change_document,
        forget_document::forget_document,
        join_document::join_document,
        merge_version::merge_version,
        open_document::open_document,
        restart_document::restart_document,
        save_document::{Settled, save_document},
    },
    editing_connection::Connection,
    editing_limits::{Allowance, LONGEST_CURSOR, is_due, is_forgotten},
    editing_model::{Editor, News, Opened, Opening, Seat, name_of, not_open},
    editing_open::Open,
    editing_rooms::{Present, Room, Rooms, To},
    editing_store as store,
};

/// How long a version that couldn't be saved waits for the next try.
const RETRY_MS: i64 = 60_000;

/// How often it is noted that somebody still has a document open.
const USED_MS: i64 = 60 * 60 * 1000;

/// Everything that people edit at the moment.
#[derive(Clone)]
pub struct Editing(Arc<Desk>);

pub(crate) struct Desk {
    store: Store,
    files: Files,
    rooms: Rooms,
    connections: AtomicU64,
}

/// Somebody who edits, and what tells them apart from everybody else.
#[derive(Clone, Debug)]
pub struct Person {
    pub visitor: Visitor,
    /// Only they can go on as an editor that they were before. Such as the ID of their app.
    pub holder: String,
    /// The app or system that they use, for others to see.
    pub device: String,
}

fn encoded(bytes: &[u8]) -> String {
    BASE64_STANDARD.encode(bytes)
}

impl Editing {
    pub fn new(store: Store, files: Files) -> Self {
        Self(Arc::new(Desk { store, files, rooms: Rooms::default(), connections: AtomicU64::new(1) }))
    }

    /// Runs `work` with the document, in one piece with everything else in the database.
    async fn with_open<T: Send + 'static>(
        &self,
        artifact: ArtifactId,
        work: impl FnOnce(&mut Tx<'_>, &Desk, &mut Open) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (desk, is_done) = (Arc::clone(&self.0), Arc::new(AtomicBool::new(false)));
        let done = Arc::clone(&is_done);
        let result = self.0.store.write(move |tx| {
            let known = desk.rooms.take(artifact);
            let before = known.as_ref().map(Open::mark);
            let mut open = match known {
                Some(open) => open,
                None => open_document(tx, &desk.files, artifact)?,
            };
            let result = work(tx, &desk, &mut open);
            // After a failure the database goes back to how it was, and only an untouched document fits that.
            let is_right = result.is_ok() || before.is_some_and(|before| before == open.mark());
            if is_right && !open.document.is_harmed() {
                desk.rooms.put(open);
            }
            done.store(result.is_ok(), Ordering::Relaxed);
            result
        });
        let result = result.await;
        if result.is_err() && is_done.load(Ordering::Relaxed) {
            // The database didn't keep it in the end.
            self.0.rooms.take(artifact);
        }
        result
    }

    /// Lets somebody edit. What others do from now on comes with the connection.
    pub async fn open(
        &self,
        person: Person,
        artifact: ArtifactId,
        opening: Opening,
    ) -> Result<(Opened, Connection)> {
        let number = self.0.connections.fetch_add(1, Ordering::Relaxed);
        let answer = self.with_open(artifact, move |tx, desk, open| {
            person.visitor.check_write(tx.connection(), artifact)?;
            let news = merge_version(tx, &desk.files, open)?;
            let (editor, by) = join_document(tx, open, &person.visitor, &person.holder, &opening)?;
            // Somebody who can't go on as before has to begin with everything.
            let goes_on = opening.document == Some(open.id) && opening.editor == Some(editor);
            let has = opening.has.filter(|_| goes_on);
            let changes = match has {
                Some(has) => open.document.since(&has)?,
                None => open.document.everything()?,
            };
            let now_ms = tx.now().as_millisecond();
            let shown = Editor { editor: editor.to_string(), by, device: person.device, cursor: None };
            let present = Present {
                connection: number,
                editor,
                holder: person.holder,
                visitor: person.visitor,
                shown,
                allowance: Allowance::new(now_ms),
            };
            let hears = desk.rooms.enter(artifact, present, now_ms)?;
            let mut people = desk.rooms.within(artifact, |room| room.shown()).unwrap_or_default();
            people.retain(|other| other.editor != editor.to_string());
            let opened = Opened {
                document: open.id,
                editor: editor.to_string(),
                kind: name_of(open.document.kind()).into(),
                version: open.version,
                changes: encoded(&changes),
                known: encoded(&open.document.version()),
                people,
            };
            Ok((opened, editor, hears, news))
        });
        let (opened, editor, hears, news) = match answer.await {
            Ok(answer) => answer,
            Err(error) => {
                self.0.leave(artifact, number);
                return Err(error);
            }
        };
        self.0.pass_on(artifact, To::Others(number), &news);
        let desk = Arc::clone(&self.0);
        Ok((opened, Connection { desk, artifact, number, editor, hears, is_over: false }))
    }

    /// Takes what an editor did, as Loro's JSON updates. Sending the same again is safe.
    pub async fn change(&self, holder: &str, visitor: &Visitor, seat: Seat, changes: String) -> Result<()> {
        let Seat { artifact, document, editor } = seat;
        self.0.rooms.check(artifact, holder, editor, changes.len(), self.0.now_ms())?;
        let (holder, visitor) = (holder.to_owned(), visitor.clone());
        let passed_on = self.with_open(artifact, move |tx, _, open| {
            if open.id != document {
                return Err(not_open());
            }
            change_document(tx, open, &visitor, &holder, editor, &changes)
        });
        let passed_on = passed_on.await?;
        let from = self.0.connection_of(artifact, editor).unwrap_or_default();
        self.0.pass_on(artifact, To::Others(from), &passed_on);
        Ok(())
    }

    /// Passes on where an editor is. The hub doesn't look at it, and never saves it.
    pub fn point(&self, holder: &str, seat: Seat, cursor: Option<String>) -> Result<()> {
        let Seat { artifact, editor, .. } = seat;
        if cursor.as_ref().is_some_and(|cursor| cursor.len() > LONGEST_CURSOR) {
            return Err(Error::invalid("too_large", "A cursor is shorter."));
        }
        self.0.rooms.check(artifact, holder, editor, 0, self.0.now_ms())?;
        self.0.rooms.within(artifact, |room| {
            let from = room.people.iter_mut().find(|present| present.editor == editor).map(|present| {
                present.shown.cursor.clone_from(&cursor);
                present.connection
            });
            let news = News::Cursor { editor: editor.to_string(), cursor };
            room.tell(To::Others(from.unwrap_or_default()), news);
        });
        Ok(())
    }

    /// Puts a version that was published just now into what people edit at the moment.
    pub(crate) async fn take_version(&self, artifact: ArtifactId) -> Result<()> {
        if self.0.rooms.within(artifact, |_| ()).is_none() {
            return Ok(());
        }
        let news = self.with_open(artifact, |tx, desk, open| merge_version(tx, &desk.files, open)).await?;
        self.0.pass_on(artifact, To::All, &news);
        Ok(())
    }

    /// Something was deleted from the artifact, so it must not stay in the steps of the document either.
    pub(crate) async fn restart(&self, artifact: ArtifactId) -> Result<()> {
        if self.0.store.read(move |connection| store::saved(connection, artifact)).await?.is_none() {
            return Ok(());
        }
        let settled = self.with_open(artifact, |tx, desk, open| restart_document(tx, &desk.files, open));
        self.0.tell_settled(artifact, &settled.await?);
        Ok(())
    }

    /// After a start, because something may have been deleted just before.
    pub(crate) async fn restart_all(&self) -> Result<()> {
        for saved in self.0.store.read(store::all_saved).await? {
            match self.restart(saved.artifact).await {
                Err(error) if error.code() == "artifact_not_found" => self.close(saved.artifact).await?,
                restarted => restarted?,
            }
        }
        Ok(())
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.0.store.subscribe()
    }

    /// The artifact is gone.
    pub(crate) async fn close(&self, artifact: ArtifactId) -> Result<()> {
        let desk = Arc::clone(&self.0);
        let forget = move |tx: &mut Tx<'_>| {
            desk.rooms.take(artifact);
            forget_document(tx, artifact, true)
        };
        self.0.store.write(forget).await?;
        self.end_all(artifact, &Error::not_found("artifact_not_found", "There is no such artifact."));
        Ok(())
    }

    /// What people wrote stays in the document.
    pub(crate) fn end_all(&self, artifact: ArtifactId, why: &Error) {
        self.0.end(artifact, &closed(why), |_| true);
    }

    /// Ends the connections of everybody who may not change this artifact any more.
    pub(crate) async fn check_access(&self, artifact: ArtifactId) -> Result<()> {
        let people = self.0.rooms.within(artifact, |room| room.people.clone()).unwrap_or_default();
        for Present { connection: number, visitor, .. } in people {
            let asked = self.0.store.read(move |connection| visitor.check_write(connection, artifact)).await;
            if let Err(error) = asked {
                self.0.end(artifact, &closed(&error), |present| present.connection == number);
            }
        }
        Ok(())
    }

    pub(crate) async fn check_all(&self) -> Result<()> {
        for artifact in self.0.rooms.artifacts() {
            self.check_access(artifact).await?;
        }
        Ok(())
    }

    /// Everything that is due now: new versions, and what nobody needs any more.
    pub async fn tend(&self) -> Result<()> {
        let now_ms = self.0.now_ms();
        let all = self.0.store.read(store::all_saved).await?;
        for saved in &all {
            let artifact = saved.artifact;
            let look = |room: &mut Room| (room.left_at_ms, room.not_before_ms);
            let (left, not_before) = self.0.rooms.within(artifact, look).unwrap_or_default();
            let unsaved = self.0.rooms.unsaved(artifact);
            let is_open = self.0.rooms.has_people(artifact);
            if is_open && now_ms - saved.used_at_ms > USED_MS {
                self.0.store.write(move |tx| store::mark_used(tx.connection(), artifact, now_ms)).await?;
            }
            if is_forgotten(saved, now_ms) && !is_open {
                self.0.store.write(move |tx| forget_document(tx, artifact, false)).await?;
            } else if now_ms >= not_before && is_due(saved, left, unsaved, now_ms) {
                self.save(artifact).await?;
            }
        }
        let unsaved: Vec<_> =
            all.iter().filter(|one| one.changed_at_ms.is_some()).map(|one| one.artifact).collect();
        self.0.rooms.tidy(&unsaved);
        Ok(())
    }

    async fn save(&self, artifact: ArtifactId) -> Result<()> {
        let saved = self.with_open(artifact, |tx, desk, open| save_document(tx, &desk.files, open)).await;
        match saved {
            Ok(settled) => self.0.tell_settled(artifact, &settled),
            Err(error) if error.code() == "artifact_not_found" => self.close(artifact).await?,
            Err(error) => {
                // What people wrote is still in the document.
                tracing::error!(%artifact, "saving what was edited failed: {error}");
                let later = self.0.now_ms() + RETRY_MS;
                self.0.rooms.wait_until(artifact, later);
            }
        }
        Ok(())
    }
}

/// Coming back only helps if something else went wrong than their rights.
fn closed(error: &Error) -> News {
    News::Closed { code: error.code().into(), message: error.message().into(), again: false }
}

impl Desk {
    fn now_ms(&self) -> i64 {
        self.store.clock.now().as_millisecond()
    }

    fn connection_of(&self, artifact: ArtifactId, editor: u64) -> Option<u64> {
        let find =
            |room: &mut Room| room.people.iter().find(|one| one.editor == editor).map(|one| one.connection);
        self.rooms.within(artifact, find).flatten()
    }

    fn pass_on(&self, artifact: ArtifactId, to: To, changes: &[u8]) {
        if !changes.is_empty() {
            self.rooms.within(artifact, |room| room.tell(to, News::Changed { changes: encoded(changes) }));
        }
    }

    fn tell_settled(&self, artifact: ArtifactId, settled: &Settled) {
        self.pass_on(artifact, To::All, &settled.changes);
        if let Some(version) = settled.version {
            self.rooms.within(artifact, |room| room.tell(To::All, News::Saved { version }));
        }
        if settled.is_new {
            let (code, message) = ("new_document".into(), "The document begins again.".into());
            self.end(artifact, &News::Closed { code, message, again: true }, |_| true);
        }
    }

    fn end(&self, artifact: ArtifactId, news: &News, is_meant: impl Fn(&Present) -> bool) {
        let now_ms = self.now_ms();
        self.rooms.within(artifact, |room| room.end(now_ms, news, is_meant));
    }

    pub(crate) fn leave(&self, artifact: ArtifactId, number: u64) {
        let left = News::Closed { code: "left".into(), message: "You left.".into(), again: false };
        self.end(artifact, &left, |present| present.connection == number);
    }
}
