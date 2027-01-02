use std::{
    ops::{Deref, DerefMut},
    os::unix::fs::PermissionsExt,
};

use huxflux_chrome::{Chrome, ChromePlace};
use huxflux_kernel::Clock;
use huxflux_protocol::ChromeState;
use huxflux_testkit::Chromium;
use tempfile::TempDir;
use tokio::fs;

use super::{script, until};

/// Somebody with a Chromium, and the window of the extension open in a tab.
pub(crate) struct User {
    pub(crate) chrome: Chrome,
    pub(crate) place: ChromePlace,
    pub(crate) clock: Clock,
    browser: Option<Chromium>,
    home: TempDir,
}

impl Deref for User {
    type Target = Chromium;

    fn deref(&self) -> &Chromium {
        self.browser.as_ref().unwrap()
    }
}

impl DerefMut for User {
    fn deref_mut(&mut self) -> &mut Chromium {
        self.browser.as_mut().unwrap()
    }
}

impl User {
    /// Without a browser yet.
    pub(crate) async fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join(".config/chromium")).await.unwrap();
        let program = home.path().join("hux");
        fs::write(&program, script()).await.unwrap();
        fs::set_permissions(&program, PermissionsExt::from_mode(0o700)).await.unwrap();
        let runner = home.path().join("runner");
        fs::create_dir(&runner).await.unwrap();
        let (place, clock) = (ChromePlace::of(&runner, home.path(), &program), Clock::default());
        let chrome = Chrome::new(place.clone(), clock.clone());
        Self { chrome, place, clock, browser: None, home }
    }

    /// With a Chromium that is connected.
    pub(crate) async fn connected() -> Self {
        let mut user = Self::new().await;
        let code = user.chrome.connect().await.unwrap();
        user.opens_browser().await;
        user.types_code(&code.code).await;
        user.until(ChromeState::Connected).await;
        user
    }

    pub(crate) async fn until(&self, wanted: ChromeState) {
        until(&format!("{wanted:?}"), async || self.chrome.state().await.unwrap() == wanted).await;
    }

    pub(crate) async fn opens_browser(&mut self) {
        let extension = self.place.folder.join("extension");
        self.browser = Some(Chromium::open(self.home.path(), &extension).await);
    }

    pub(crate) async fn closes_browser(&mut self) {
        self.browser.take().unwrap().close().await;
    }
}
