//! Which chats the user is looking at now, in any app. Nothing is sent about those.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use huxflux_kernel::AgentId;
use tokio::{sync::Notify, time::Instant};

/// An app that connects again is still looked at.
const LINGER: Duration = Duration::from_secs(3);

/// One for the whole hub. Copies are the same list.
#[derive(Clone, Debug)]
pub struct Lookers {
    chats: Arc<Mutex<HashMap<AgentId, Looked>>>,
    began: Arc<Notify>,
    linger: Duration,
}

#[derive(Debug)]
struct Looked {
    apps: usize,
    /// Counts when no app is left.
    until: Instant,
}

/// The user looks at these chats until it is dropped.
#[must_use]
pub struct Looking {
    lookers: Lookers,
    chats: HashSet<AgentId>,
}

impl Default for Lookers {
    fn default() -> Self {
        Self::new(LINGER)
    }
}

impl Lookers {
    pub fn new(linger: Duration) -> Self {
        Self { chats: Arc::default(), began: Arc::default(), linger }
    }

    /// A chat that doesn't exist changes nothing, because it may have been deleted just now.
    pub fn look(&self, chats: HashSet<AgentId>) -> Looking {
        let mut known = self.known();
        for chat in &chats {
            known.entry(*chat).or_insert(Looked { apps: 0, until: Instant::now() }).apps += 1;
        }
        drop(known);
        if !chats.is_empty() {
            self.began.notify_one();
        }
        Looking { lookers: self.clone(), chats }
    }

    pub(crate) fn now(&self) -> HashSet<AgentId> {
        let mut known = self.known();
        known.retain(|_, looked| looked.apps > 0 || looked.until > Instant::now());
        known.keys().copied().collect()
    }

    /// Waits until the user looks at something more.
    pub(crate) async fn began(&self) {
        self.began.notified().await;
    }

    fn known(&self) -> MutexGuard<'_, HashMap<AgentId, Looked>> {
        self.chats.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        let until = Instant::now() + self.lookers.linger;
        let mut known = self.lookers.known();
        for chat in &self.chats {
            if let Some(looked) = known.get_mut(chat) {
                looked.apps = looked.apps.saturating_sub(1);
                looked.until = until;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_chat_is_looked_at_until_the_last_app_has_been_gone_for_a_moment() {
        let (lookers, chat) = (Lookers::default(), AgentId::generate());
        let look = || lookers.look(HashSet::from([chat]));
        let (one, two) = (look(), look());
        drop(one);
        tokio::time::advance(LINGER * 2).await;
        assert_eq!(lookers.now(), HashSet::from([chat]), "the other still shows it");
        drop(two);
        assert_eq!(lookers.now(), HashSet::from([chat]), "it may only connect again");
        tokio::time::advance(LINGER).await;
        assert_eq!(lookers.now(), HashSet::new());
    }
}
