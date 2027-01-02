#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod control;
mod watching;

use std::{sync::Arc, time::Duration};

use huxflux_kernel::{ClientId, WorkspaceId};
use huxflux_live::{Screens, Session};
use huxflux_protocol::{Picture, Screen, ScreenPlace, WatchScreen};

/// One screen that shows something, and those who look at it.
struct World {
    screens: Arc<Screens>,
    session: Arc<Session>,
    workspace: WorkspaceId,
}

impl World {
    fn new() -> Self {
        let (screens, workspace) = (Arc::new(Screens::default()), WorkspaceId::generate());
        let session = screens.open(workspace, "Nothing is open.");
        session.runs();
        Self { screens, session, workspace }
    }

    fn place(&self, client: ClientId) -> ScreenPlace {
        ScreenPlace { workspace: self.workspace, client }
    }

    async fn watch(&self, client: ClientId, after: Option<u64>) -> Screen {
        self.screens.watch(WatchScreen { place: self.place(client), after, wait_ms: 60_000 }).await.unwrap()
    }
}

fn picture(content: &str) -> Picture {
    Picture { width: 1, height: 1, media_type: "image/jpeg".into(), base64: content.into() }
}

fn shown(screen: &Screen) -> &str {
    screen.picture.as_ref().map_or("", |picture| &picture.base64)
}

const MOMENT: Duration = Duration::from_millis(10);
