//! What waits for the buffer's writer, and when it saves that.

use std::{sync::Arc, time::Duration};

use rusqlite::Connection;
use tokio::{
    sync::{Notify, mpsc},
    time::{Instant, sleep_until},
};

use crate::runner_buffer::Write;

/// How many waiting requests share one save, which is the slow part.
const MAX_BATCH: usize = 1024;
/// Nobody sees such a delay, and with many agents that write, most of the work is saving and sending each piece.
const BETWEEN_SAVES: Duration = Duration::from_millis(20);

pub(crate) type Ask = Box<dyn FnOnce(&Connection) + Send>;

pub(crate) enum Request {
    Write(Write),
    /// Answers once everything before it is saved.
    Ask(Ask),
    Acknowledge(u64),
    Stop,
}

#[derive(Clone)]
pub(crate) struct Sender {
    pub(crate) queue: mpsc::Sender<Request>,
    reads: mpsc::Sender<Ask>,
    hurry: Arc<Notify>,
}

pub(crate) struct Requests {
    queue: mpsc::Receiver<Request>,
    reads: mpsc::Receiver<Ask>,
    hurry: Arc<Notify>,
    waiting: Vec<Request>,
    next_save: Instant,
}

pub(crate) enum Next {
    Save(Vec<Request>),
    /// Only about what is saved already.
    Read(Ask),
}

pub(crate) fn requests() -> (Sender, Requests) {
    let (queue, waiting) = mpsc::channel(MAX_BATCH);
    let (reads, questions) = mpsc::channel(1);
    let hurry = Arc::<Notify>::default();
    let sender = Sender { queue, reads, hurry: Arc::clone(&hurry) };
    let requests =
        Requests { queue: waiting, reads: questions, hurry, waiting: Vec::new(), next_save: Instant::now() };
    (sender, requests)
}

/// An error means that the writer has ended.
impl Sender {
    pub(crate) async fn send(&self, request: Request) -> Result<(), ()> {
        self.queue.send(request).await.map_err(drop)
    }

    /// Somebody waits for the answer, so everything until here is saved without a pause.
    pub(crate) async fn ask(&self, ask: Ask) -> Result<(), ()> {
        self.send(Request::Ask(ask)).await?;
        self.hurry.notify_one();
        Ok(())
    }

    pub(crate) async fn read(&self, ask: Ask) -> Result<(), ()> {
        self.reads.send(ask).await.map_err(drop)
    }
}

impl Requests {
    /// The first one after a quiet time is saved at once. `None` when nobody can send any more.
    pub(crate) async fn next(&mut self) -> Option<Next> {
        // Before anything else. The hub waits for these, and there can always be more to save.
        if let Ok(read) = self.reads.try_recv() {
            return Some(Next::Read(read));
        }
        if self.waiting.is_empty() {
            tokio::select! {
                Some(read) = self.reads.recv() => return Some(Next::Read(read)),
                count = self.queue.recv_many(&mut self.waiting, MAX_BATCH) => if count == 0 { return None },
            }
        }
        if self.waiting.len() < MAX_BATCH {
            tokio::select! {
                Some(read) = self.reads.recv() => return Some(Next::Read(read)),
                () = self.hurry.notified() => {}
                () = sleep_until(self.next_save) => {}
            }
        }
        while self.waiting.len() < MAX_BATCH
            && let Ok(request) = self.queue.try_recv()
        {
            self.waiting.push(request);
        }
        let is_full = self.waiting.len() == MAX_BATCH;
        self.next_save = Instant::now() + if is_full { Duration::ZERO } else { BETWEEN_SAVES };
        Some(Next::Save(std::mem::take(&mut self.waiting)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn next(requests: &mut Requests) -> (u128, usize) {
        let start = Instant::now();
        let count = match requests.next().await.unwrap() {
            Next::Save(requests) => requests.len(),
            Next::Read(_) => 0,
        };
        (start.elapsed().as_millis(), count)
    }

    #[tokio::test(start_paused = true)]
    async fn what_comes_in_quick_succession_is_saved_together() {
        let (sender, mut requests) = requests();
        let write = async |count| {
            for _ in 0..count {
                sender.send(Request::Write(Write::Running)).await.unwrap();
            }
        };
        write(1).await;
        assert_eq!(next(&mut requests).await, (0, 1), "nothing was saved just before");
        write(3).await;
        sender.read(Box::new(|_| {})).await.unwrap();
        assert_eq!(next(&mut requests).await, (0, 0), "a read doesn't wait");
        write(2).await;
        assert_eq!(next(&mut requests).await, (20, 5));
        write(1).await;
        sender.ask(Box::new(|_| {})).await.unwrap();
        assert_eq!(next(&mut requests).await, (0, 2), "somebody waits for an answer");
        write(MAX_BATCH).await;
        sender.read(Box::new(|_| {})).await.unwrap();
        assert_eq!(next(&mut requests).await, (0, 0), "a read goes first, however much waits");
        assert_eq!(next(&mut requests).await, (0, MAX_BATCH));
        write(1).await;
        assert_eq!(next(&mut requests).await, (0, 1), "with so much, it goes on at once");
        write(1).await;
        drop(sender);
        assert_eq!(next(&mut requests).await.1, 1, "what was sent is still saved");
        assert!(requests.next().await.is_none());
    }
}
