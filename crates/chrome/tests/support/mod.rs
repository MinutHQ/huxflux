//! A user with a Chromium of their own, and a worker that uses a tab in it.

mod browser;

use std::{fs, io::stdin, path::Path, time::Duration};

pub(crate) use browser::User;
use huxflux_chrome::{Chrome, Permit, Tab};
use huxflux_hux::run_for_chrome;
use huxflux_kernel::{AgentId, Result};
use huxflux_pages::{Part, understood};
pub(crate) use huxflux_testkit::Websites as Site;
use tokio::time::{Instant, sleep};

const HOST: &str = "HUXFLUX_TEST_HOST";

/// Chrome starts a script, which starts this test. What the test itself says goes nowhere.
pub(crate) fn script() -> String {
    let test = std::env::current_exe().unwrap();
    format!(
        "#!/bin/sh\n{HOST}=\"$0\" exec '{}' --exact host --nocapture 3>&1 >/dev/null 2>&1\n",
        test.display()
    )
}

#[expect(clippy::disallowed_methods, reason = "this is `hux` then, and not a test")]
pub(crate) fn host_if_asked() {
    if let Ok(program) = std::env::var(HOST) {
        let output = fs::OpenOptions::new().write(true).open("/dev/fd/3").unwrap();
        run_for_chrome(Path::new(&program), stdin().lock(), output).unwrap();
        std::process::exit(0);
    }
}

pub(crate) async fn until(what: &str, mut is_so: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !is_so().await {
        assert!(Instant::now() < end, "never: {what}");
        sleep(Duration::from_millis(50)).await;
    }
}

/// An agent with a tab, and the sites that the user allowed it.
pub(crate) struct Worker {
    pub(crate) tab: Tab,
    pub(crate) sites: Vec<String>,
}

impl Worker {
    pub(crate) fn new(chrome: &Chrome, sites: &[String]) -> Self {
        let tab = Tab::new(chrome.clone(), AgentId::generate()).unwrap();
        Self { tab: tab.with_patience(Duration::from_secs(8)), sites: sites.to_vec() }
    }

    pub(crate) async fn parts(&self, words: &[&str]) -> Result<Vec<Part>> {
        let words: Vec<_> = words.iter().map(ToString::to_string).collect();
        let permit = Permit { name: "<b>Ada</b>".into(), sites: self.sites.clone() };
        self.tab.run(understood(&words)?, permit).await
    }

    /// The text of the answer, also if it is a refusal.
    pub(crate) async fn says(&self, words: &[&str]) -> String {
        match self.parts(words).await {
            Err(error) => format!("refused: {}", error.message()),
            Ok(parts) => {
                let text = |part: Part| if let Part::Text(text) = part { text } else { "(picture)".into() };
                parts.into_iter().map(text).collect::<Vec<_>>().join("\n")
            }
        }
    }

    /// Looks first, because numbers belong to the last look.
    pub(crate) async fn clicks(&self, name: &str) -> String {
        let number = self.number(name).await;
        self.says(&["click", &number]).await
    }

    pub(crate) async fn number(&self, name: &str) -> String {
        let page = self.says(&["look"]).await;
        let line = page.lines().find(|line| line.contains(&format!("\"{name}\"")) && line.contains("[ref="));
        let line = line.unwrap_or_else(|| panic!("no {name} in {page}"));
        let (_, rest) = line.split_once("[ref=").unwrap();
        rest.split_once(']').unwrap().0.to_owned()
    }
}
