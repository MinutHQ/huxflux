use std::sync::Arc;

use huxflux_kernel::ArtifactId;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::{
    editing_desk::Desk,
    editing_model::News,
    editing_rooms::{Note, To},
};

/// An editor that is connected. It leaves when this is dropped.
pub struct Connection {
    pub(crate) desk: Arc<Desk>,
    pub(crate) artifact: ArtifactId,
    pub(crate) number: u64,
    pub(crate) editor: u64,
    pub(crate) hears: broadcast::Receiver<Note>,
    pub(crate) is_over: bool,
}

impl Connection {
    pub fn editor(&self) -> u64 {
        self.editor
    }

    /// `None` after the connection has ended, or if this one was too slow. Then connect again.
    pub async fn next(&mut self) -> Option<News> {
        while !self.is_over {
            let Note { to, news } = match self.hears.recv().await {
                Ok(note) => note,
                Err(RecvError::Lagged(_) | RecvError::Closed) => return None,
            };
            let is_mine = match to {
                To::All => true,
                To::Others(from) => from != self.number,
                To::Only(number) => number == self.number,
            };
            if !is_mine {
                continue;
            }
            self.is_over = matches!(news, News::Closed { .. });
            if let News::People { mut people } = news {
                let own = self.editor.to_string();
                people.retain(|other| other.editor != own);
                return Some(News::People { people });
            }
            return Some(news);
        }
        None
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.desk.leave(self.artifact, self.number);
    }
}
