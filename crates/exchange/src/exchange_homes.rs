//! Artifacts whose home is another server: showing what is there, and staying up to date.

use std::time::Duration;

use huxflux_artifacts::{Copied, artifact, set_home_rights};
use huxflux_commonartifacts::{ArtifactInfo, Code, Rights};
use huxflux_kernel::{ArtifactId, ErrorKind, Result, ServerId};
use huxflux_policy::Caller;
use tokio::time::timeout;

use crate::{
    commands::{
        keep_version::{Fetched, keep_version, living_link},
        lose_home::lose_home,
    },
    exchange_files::fetch_version,
    exchange_model::{AtHome, Link, no_home},
    exchange_remote::{For, Remote},
    exchange_servers::Exchange,
    exchange_store as store,
    exchange_trouble::{Outcome, Trouble},
};

/// Before a copy is shown without asking its home.
const PATIENCE: Duration = Duration::from_secs(10);

impl Exchange {
    pub(crate) async fn link(&self, id: ArtifactId) -> Result<Option<Link>> {
        self.web.store.read(move |connection| store::link(connection, id)).await
    }

    /// Makes something from there an artifact of this hub, whose home stays there. Returns the same one each time.
    pub(crate) async fn open(&self, server: ServerId, remote_id: &str) -> Outcome<ArtifactId> {
        let asked = remote_id.to_owned();
        let known = self.web.store.write(move |tx| living_link(tx, server, &asked)).await?;
        if let Some(link) = known {
            self.look(link.artifact).await?;
            return Ok(link.artifact);
        }
        let (_, remote) = self.remote(server).await?;
        let info: ArtifactInfo = remote.get(&["artifacts", remote_id], &For::Person).await?;
        let version = &info.current;
        let manifest =
            fetch_version(&self.web, &self.files, &remote, remote_id, version, &For::Person).await?;
        let copied = Copied {
            artifact: None,
            manifest,
            by: info.updated_by.unwrap_or_default(),
            // Until someone gives it to them, and they have asked for themselves.
            agents: Rights::default(),
        };
        let link = Fetched { server, remote: remote_id.into(), version: info.current, instead_of: None };
        let kept = self.web.store.write(move |tx| keep_version(tx, link, copied)).await?;
        kept.ok_or(Trouble::Unavailable)
    }

    /// Asks the home how the artifact is now, and gets a newer version. If the user has lost access, everything that
    /// came from there is deleted.
    pub(crate) async fn look(&self, id: ArtifactId) -> Outcome<AtHome> {
        let link = self.link(id).await?.ok_or_else(no_home)?;
        let looked = self.look_at(&link).await;
        match &looked {
            Err(trouble) if trouble.is_lost() => {
                let lost = link.clone();
                self.web.store.write(move |tx| lose_home(tx, &lost)).await?;
            }
            // Until the user has signed in again, nobody knows what they may see.
            Err(trouble) if trouble.is(Code::NotSignedIn) => self.allow(id, Rights::default()).await?,
            _ => {}
        }
        looked
    }

    async fn look_at(&self, link: &Link) -> Outcome<AtHome> {
        let id = link.artifact;
        let (server, remote) = self.remote(link.server).await?;
        let path = ["artifacts", link.remote.as_str()];
        let here = self.web.store.read(move |connection| artifact(connection, Caller::User, id)).await?;
        let info: ArtifactInfo = remote.get(&path, &For::Person).await?;
        let agents = if here.given.is_empty() {
            Rights::default()
        } else {
            // What the user sees isn't yet for their agents, so it is asked for them too.
            match remote.get::<ArtifactInfo>(&path, &For::Agent(String::new())).await {
                Ok(theirs) if theirs.current == info.current => theirs.access.agents.usable(),
                Ok(_) => Rights::default(),
                Err(trouble) if trouble.is_lost() || trouble.is(Code::NotSignedIn) => Rights::default(),
                Err(trouble) => return Err(trouble),
            }
        };
        let current = here.versions.iter().find(|version| version.number == here.artifact.version);
        let current = current.map(|version| version.hash.clone()).unwrap_or_default();
        let is_new = info.current != link.synced && info.current != current;
        let has_diverged = is_new && current != link.synced;
        if is_new && !has_diverged {
            self.take(link, &remote, &info, agents).await?;
        } else {
            self.allow(id, agents).await?;
        }
        Ok(AtHome {
            server: server.id,
            server_name: server.name,
            features: server.features,
            url: info.url.filter(|url| url.starts_with("https://") || url.starts_with("http://localhost")),
            can: info.access.can.usable(),
            agents: info.access.agents.usable(),
            me: info.me,
            current: info.current,
            updated_by: info.updated_by,
            has_diverged,
        })
    }

    async fn allow(&self, id: ArtifactId, agents: Rights) -> Result<()> {
        self.web.store.write(move |tx| set_home_rights(tx, id, &agents)).await
    }

    async fn take(&self, link: &Link, remote: &Remote, info: &ArtifactInfo, agents: Rights) -> Outcome<()> {
        let who = For::Person;
        let manifest =
            fetch_version(&self.web, &self.files, remote, &link.remote, &info.current, &who).await?;
        let by = info.updated_by.clone().unwrap_or_default();
        let copied = Copied { artifact: Some(link.artifact), manifest, by, agents };
        let fetched = Fetched {
            server: link.server,
            remote: link.remote.clone(),
            version: info.current.clone(),
            instead_of: Some(link.synced.clone()),
        };
        self.web.store.write(move |tx| keep_version(tx, fetched, copied)).await?;
        Ok(())
    }

    /// After a conflict, when the user wants the version from there. Their own ones stay in the history.
    pub(crate) async fn get_newest(&self, id: ArtifactId) -> Outcome<()> {
        let link = self.link(id).await?.ok_or_else(no_home)?;
        let (_, remote) = self.remote(link.server).await?;
        let info: ArtifactInfo = remote.get(&["artifacts", &link.remote], &For::Person).await?;
        self.take(&link, &remote, &info, Rights::default()).await?;
        self.look(id).await.map(drop)
    }

    /// Before an artifact is shown. Only an answer from its home can keep it from being shown.
    pub(crate) async fn before_showing(&self, id: ArtifactId) -> Result<()> {
        if self.link(id).await?.is_none() {
            return Ok(());
        }
        let looked = timeout(PATIENCE, self.look(id)).await.unwrap_or(Err(Trouble::Unavailable));
        match looked {
            // The user can't see it there until they sign in again. What was made here is theirs.
            Err(trouble) if trouble.is(Code::NotSignedIn) => {
                let read = move |connection: &_| artifact(connection, Caller::User, id);
                let here = self.web.store.read(read).await?;
                let is_copy =
                    here.versions.iter().any(|one| one.number == here.artifact.version && one.copied);
                if is_copy { Err(trouble.into()) } else { Ok(()) }
            }
            Err(Trouble::Here(error)) if error.kind() == ErrorKind::Internal => Err(error),
            // If access is gone, what came from there is too. Any other answer says nothing about access.
            _ => Ok(()),
        }
    }
}
