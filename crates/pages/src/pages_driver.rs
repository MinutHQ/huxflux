//! The program that controls the browser, as data: another one needs no change here.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use serde::Deserialize;
use tokio::fs;

const BUILT_IN: &str = include_str!("driver.json");

/// For a browser that runs next to our limits. Only places that no agent can change, unless the user chose another.
const ON_A_MAC: [&str; 3] = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
];

/// It runs next to the browser, with the same limits.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Driver {
    pub program: String,
    /// The official command. Runs only when the user does it.
    pub install: String,
    /// Names in `PATH`, or paths in the user's home, where `*` stands for one folder.
    pub browsers: Vec<String>,
    pub install_browser: String,
    /// `{browser}` and `{proxy}` are filled in.
    pub environment: BTreeMap<String, String>,
    /// What to run for each command of the agent, one after another. `{driver}` is the program, and `{1}` a value.
    pub commands: BTreeMap<String, Vec<Vec<String>>>,
    /// Without it, the user can't see or use the browser.
    #[serde(default)]
    pub stream: Option<StreamAt>,
}

/// Where the driver sends pictures and takes inputs, over a WebSocket on `localhost`. The messages are those of the
/// built-in driver.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamAt {
    pub port: u16,
    pub path: String,
}

/// Where the user has them, if it isn't one of the usual places.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Programs {
    pub driver: Option<PathBuf>,
    pub browser: Option<PathBuf>,
}

fn missing(what: &str, how: &str) -> Error {
    let text = format!("{what} is missing on this machine. The user can {how}.");
    Error::not_found("browser_missing", text)
}

/// The one that the user chose, or Chrome where a Mac has it.
pub(crate) async fn beside(programs: &Programs) -> Result<PathBuf> {
    if let Some(chosen) = &programs.browser {
        return real(chosen).await.ok_or_else(|| missing("The chosen browser", "choose another"));
    }
    for known in ON_A_MAC {
        if let Some(found) = real(Path::new(known)).await {
            return Ok(found);
        }
    }
    Err(missing("Google Chrome", "install it from https://www.google.com/chrome"))
}

pub(crate) struct Found {
    pub(crate) driver: PathBuf,
    pub(crate) browser: PathBuf,
}

impl Driver {
    pub fn built_in() -> Result<Self> {
        Ok(serde_json::from_str(BUILT_IN)?)
    }

    pub(crate) async fn find(&self, programs: &Programs, path: &[PathBuf], home: &Path) -> Result<Found> {
        let missing = |what: &str, command: &str| missing(what, &format!("install it with `{command}`"));
        let driver = match &programs.driver {
            Some(driver) => real(driver).await,
            None => in_path(&self.program, path).await,
        };
        let driver = driver.ok_or_else(|| missing(&self.program, &self.install))?;
        let mut browser = None;
        for known in programs.browser.iter().map(|path| path.to_string_lossy()).chain(
            // Another one would be a surprise if the user chose one.
            self.browsers.iter().filter(|_| programs.browser.is_none()).map(Into::into),
        ) {
            browser = match known.strip_prefix("~/") {
                Some(rest) => matching(home, rest).await,
                None if known.contains('/') => real(Path::new(&*known)).await,
                None => in_path(&known, path).await,
            };
            if browser.is_some() {
                break;
            }
        }
        let browser = browser.ok_or_else(|| missing("A browser", &self.install_browser))?;
        Ok(Found { driver, browser })
    }

    pub(crate) fn environment(&self, found: &Found, proxy: &str) -> BTreeMap<String, String> {
        let filled = |value: &String| {
            value.replace("{browser}", &found.browser.to_string_lossy()).replace("{proxy}", proxy)
        };
        self.environment.iter().map(|(name, value)| (name.clone(), filled(value))).collect()
    }

    /// Values stay one word each, whatever is in them.
    pub(crate) fn commands(&self, name: &str, values: &[String], driver: &Path) -> Result<Vec<Vec<String>>> {
        let commands = self.commands.get(name).ok_or_else(|| {
            Error::invalid("browser_command", format!("{} can't do `{name}`.", self.program))
        })?;
        let fill = |word: &String| {
            if word == "{driver}" {
                return driver.to_string_lossy().into_owned();
            }
            let places = (1..).zip(values).map(|(number, value)| (format!("{{{number}}}"), value));
            // Only the first that fits, because a value can look like a place itself.
            let mut fitting = places.filter(|(place, _)| word.contains(place));
            fitting.next().map_or_else(|| word.clone(), |(place, value)| word.replace(&place, value))
        };
        Ok(commands.iter().map(|command| command.iter().map(fill).collect()).collect())
    }
}

async fn real(path: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(path).await.ok()?;
    fs::metadata(&real).await.is_ok_and(|data| data.is_file()).then_some(real)
}

async fn in_path(name: &str, path: &[PathBuf]) -> Option<PathBuf> {
    for folder in path {
        if let Some(found) = real(&folder.join(name)).await {
            return Some(found);
        }
    }
    None
}

/// The last one by name, which is usually the newest.
async fn matching(folder: &Path, pattern: &str) -> Option<PathBuf> {
    let (first, rest) = pattern.split_once('/').unwrap_or((pattern, ""));
    let mut names = vec![first.to_owned()];
    if let Some((start, end)) = first.split_once('*') {
        names.clear();
        let mut entries = fs::read_dir(folder).await.ok()?;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(start) && name.ends_with(end) {
                names.push(name);
            }
        }
        names.sort();
    }
    for name in names.iter().rev() {
        let at = folder.join(name);
        let found = if rest.is_empty() { real(&at).await } else { Box::pin(matching(&at, rest)).await };
        if found.is_some() {
            return found;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages_words::NAMES;

    #[test]
    fn the_built_in_driver_knows_every_command() {
        let driver = Driver::built_in().unwrap();
        assert_eq!(driver.commands.keys().map(String::as_str).collect::<Vec<_>>(), NAMES);
    }

    #[test]
    fn a_value_stays_one_word() {
        let driver = Driver::built_in().unwrap();
        let values = ["7".to_owned(), "{1} --x {driver}".to_owned()];
        let commands = driver.commands("type", &values, Path::new("/d")).unwrap();
        assert_eq!(commands, [["/d", "fill", "@e7", "--", "{1} --x {driver}"]]);
        assert!(driver.commands("other", &values, Path::new("/d")).is_err());
    }
}
