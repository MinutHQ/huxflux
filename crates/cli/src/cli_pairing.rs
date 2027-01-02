use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail};
use huxflux_kernel::{Token, is_this_computer};
use serde::{Deserialize, Serialize};
use tokio::{fs, io::AsyncWriteExt, sync::watch};
use url::Url;

use crate::{
    cli_api::HubApi,
    cli_settings::{Device, Settings},
};

#[derive(Debug, Default, clap::Args)]
pub(crate) struct RunnerArguments {
    /// A pairing code from the hub, the first time that this computer connects to it
    #[arg(long)]
    pub(crate) code: Option<String>,
    /// The name to show for this computer [default: its host name]
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Has the token of a machine that the hub made
    #[arg(long, hide = true, conflicts_with = "code")]
    pub(crate) token_file: Option<PathBuf>,
    /// Has a code of a machine that the hub made. It is deleted once it was used
    #[arg(long, hide = true, conflicts_with_all = ["code", "token_file"])]
    pub(crate) code_file: Option<PathBuf>,
}

/// How this computer connects to its hub.
#[derive(Clone, Debug)]
pub(crate) struct Pairing {
    settings: Settings,
    name: String,
    saved: Saved,
    /// Whoever made this machine puts its token there.
    given_in: Option<PathBuf>,
    token: watch::Sender<Token>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    hub: Url,
    token: String,
}

impl Pairing {
    /// Pairs with the code if there is one. A hub on this computer needs none.
    pub(crate) async fn prepare(
        settings: &Settings,
        code: Option<String>,
        code_file: Option<PathBuf>,
        name: Option<String>,
    ) -> anyhow::Result<Self> {
        let name = name.unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
        let settings = settings.clone();
        let given = match &code_file {
            Some(file) if fs::try_exists(file).await? => Some(read_given(file).await?),
            _ => None,
        };
        let code = code.or(given);
        let saved = match (code, load(&settings).await?) {
            (Some(code), _) => pair(&settings, &code, &name).await?,
            // A token belongs to one hub and must not be sent to another.
            (None, Some(saved)) if is_same_hub(&saved.hub, &settings.hub) => saved,
            (None, _) => pair_locally(&settings, &name).await?,
        };
        // Whoever starts this again puts a new one there, or none.
        if let Some(file) = code_file {
            fs::remove_file(file).await.ok();
        }
        let token = watch::Sender::new(saved.token.clone().into());
        Ok(Self { settings, name, saved, given_in: None, token })
    }

    pub(crate) async fn given(settings: &Settings, file: PathBuf) -> anyhow::Result<Self> {
        let saved = Saved { hub: settings.hub.clone(), token: read_given(&file).await? };
        let token = watch::Sender::new(saved.token.clone().into());
        Ok(Self { settings: settings.clone(), name: String::new(), saved, given_in: Some(file), token })
    }

    pub(crate) fn token(&self) -> &str {
        &self.saved.token
    }

    /// Follows `renew`.
    pub(crate) fn followed_token(&self) -> watch::Receiver<Token> {
        self.token.subscribe()
    }

    /// For when the hub no longer knows this machine. Works only with a hub on this computer.
    pub(crate) async fn renew(&mut self) -> anyhow::Result<()> {
        self.saved = match &self.given_in {
            Some(file) => Saved { hub: self.saved.hub.clone(), token: read_given(file).await? },
            None => pair_locally(&self.settings, &self.name).await?,
        };
        self.token.send_replace(self.saved.token.clone().into());
        Ok(())
    }
}

async fn read_given(file: &Path) -> anyhow::Result<String> {
    let token = fs::read_to_string(file).await.with_context(|| format!("read {}", file.display()))?;
    Ok(token.trim().to_owned())
}

/// The hub on this computer stays the same one when its port changes.
fn is_same_hub(one: &Url, other: &Url) -> bool {
    one == other || is_this_computer(one) && is_this_computer(other)
}

async fn pair_locally(settings: &Settings, name: &str) -> anyhow::Result<Saved> {
    let code = HubApi::on_this_computer(settings).await?.create_code(Device::Machine).await?;
    pair(settings, &code, name).await
}

async fn pair(settings: &Settings, code: &str, name: &str) -> anyhow::Result<Saved> {
    let token = HubApi::new(settings.hub_address().clone())?.pair_machine(code, name).await?;
    let saved = Saved { hub: settings.hub.clone(), token };
    save(settings, &saved).await?;
    Ok(saved)
}

fn file(settings: &Settings) -> PathBuf {
    settings.runner_home().join("pairing.json")
}

async fn load(settings: &Settings) -> anyhow::Result<Option<Saved>> {
    let path = file(settings);
    match fs::read(&path).await {
        Ok(text) => Ok(Some(serde_json::from_slice(&text).with_context(|| path.display().to_string())?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => bail!("read {}: {error}", path.display()),
    }
}

async fn save(settings: &Settings, saved: &Saved) -> anyhow::Result<()> {
    let path = file(settings);
    let mut folder = fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    folder.mode(0o700);
    folder.create(settings.runner_home()).await?;
    // Moved into place, so that a crash can't leave half a file.
    let new = path.with_extension("new");
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&new).await.with_context(|| format!("write {}", new.display()))?;
    file.write_all(&serde_json::to_vec(saved)?).await?;
    file.sync_all().await?;
    fs::rename(&new, &path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_only_for_the_hub_it_came_from() {
        let same = |one: &str, other: &str| is_same_hub(&one.parse().unwrap(), &other.parse().unwrap());
        assert!(same("https://a.example.com", "https://a.example.com/"));
        assert!(!same("https://a.example.com", "https://b.example.com"));
        assert!(!same("https://a.example.com", "http://a.example.com"));
        assert!(!same("https://a.example.com", "http://127.0.0.1:1"));
        assert!(same("http://127.0.0.1:1", "http://localhost:2"));
    }

    #[tokio::test]
    async fn another_hub_needs_a_code() {
        let home = tempfile::tempdir().unwrap();
        let first = Settings::for_test(home.path(), "https://a.example.com");
        save(&first, &Saved { hub: first.hub.clone(), token: "token".into() }).await.unwrap();
        assert_eq!(Pairing::prepare(&first, None, None, None).await.unwrap().token(), "token");
        let second = Settings::for_test(home.path(), "https://b.example.com");
        assert!(Pairing::prepare(&second, None, None, None).await.is_err());
    }
}
