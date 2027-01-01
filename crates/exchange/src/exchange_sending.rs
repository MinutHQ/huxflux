//! Sends versions of artifacts to other servers.

use huxflux_agents::agent;
use huxflux_artifacts::{artifact, manifest};
use huxflux_commonartifacts::{ArtifactInfo, Code, NewArtifact, NewVersion, Obstacle, Space};
use huxflux_kernel::{ArtifactId, Error, ErrorKind, Result, ServerId};
use huxflux_policy::{Attempted, Caller};
use reqwest::Method;

use crate::{
    commands::{
        finish_push::{Pushed, finish_push},
        plan_push::plan_push,
    },
    exchange_files::send_files,
    exchange_model::{NewHome, no_home},
    exchange_pushes_model::Push,
    exchange_pushes_store as pushes,
    exchange_remote::{Extra, For},
    exchange_servers::Exchange,
};
use huxflux_outbound::{Outcome, Trouble};

impl Exchange {
    /// Sends it and saves what became of it. The error is for whoever waits for it.
    pub(crate) async fn push(&self, push: Push) -> Outcome<()> {
        let sent = self.send(&push).await;
        let result = match &sent {
            Ok(info) => Pushed::There { remote: info.id.clone(), version: info.current.clone() },
            // It may have saved it nevertheless.
            Err(Trouble::Unavailable | Trouble::Broken(_)) => Pushed::NotYet,
            Err(trouble) if trouble.is(Code::RateLimited) => Pushed::NotYet,
            Err(trouble) => Pushed::Refused(why(trouble)),
        };
        self.web.store.write(move |tx| finish_push(tx, &push, result)).await?;
        sent.map(drop)
    }

    /// For the user, who waits for it.
    pub(crate) async fn push_newest(
        &self,
        caller: Caller,
        id: ArtifactId,
        to: Option<NewHome>,
    ) -> Outcome<()> {
        let mut to = to;
        loop {
            let place = to.take();
            let plan = self.web.store.write(move |tx| {
                let newest = artifact(tx.connection(), caller, id)?.artifact.version;
                Ok((plan_push(tx, caller, id, place)?, newest))
            });
            let (Attempted::Done(push), newest) = plan.await? else { return Ok(()) };
            let sent = push.version;
            self.push(push).await?;
            // An earlier version was still on its way, and its answer lost.
            if sent == newest {
                return Ok(());
            }
        }
    }

    async fn send(&self, push: &Push) -> Outcome<ArtifactInfo> {
        let (id, number, by) = (push.artifact, push.version, push.agent);
        let read = self.web.store.read(move |connection| {
            let agent = by.map(|by| agent(connection, by)).transpose()?;
            Ok((manifest(connection, id, number)?, agent.map(|agent| agent.name)))
        });
        let ((manifest, sealed), agent) = read.await?;
        let who = agent.map_or(For::Person, For::Agent);
        let (server, remote) = self.remote(push.server).await?;
        server.limits.check(&manifest, &sealed.json).map_err(|obstacle| refused(&obstacle))?;
        let info: ArtifactInfo = if let Some(space) = &push.space {
            send_files(&self.files, &remote, ["spaces", space], &manifest, &who).await?;
            let new = NewArtifact { space: space.clone(), manifest: sealed.json };
            let extra = Extra { key: Some(push.key.clone()), ..Extra::default() };
            remote.send(Method::POST, &["artifacts"], &who, Some(&new), extra).await?
        } else {
            let link = self.link(id).await?.ok_or_else(no_home)?;
            let now: ArtifactInfo = remote.get(&["artifacts", &link.remote], &who).await?;
            if now.current == sealed.id {
                return Ok(now);
            }
            send_files(&self.files, &remote, ["artifacts", &link.remote], &manifest, &who).await?;
            let new = NewVersion { based_on: Some(link.synced), manifest: sealed.json };
            let path = ["artifacts", link.remote.as_str(), "versions"];
            remote.send(Method::POST, &path, &who, Some(&new), Extra::default()).await?
        };
        if info.current != sealed.id {
            return Err(Trouble::Broken("it saved something else than it was sent."));
        }
        Ok(info)
    }

    /// Everything that agents want sent and that is due. Returns when to look again.
    pub(crate) async fn push_due(&self) -> Result<Option<i64>> {
        loop {
            let now_ms = self.web.store.clock.now().as_millisecond();
            let due = self.web.store.read(move |connection| pushes::due(connection, now_ms)).await?;
            if due.is_empty() {
                return self.web.store.read(pushes::next_due).await;
            }
            for push in due {
                if let Err(Trouble::Here(error)) = self.push(push).await
                    && error.kind() == ErrorKind::Internal
                {
                    return Err(error);
                }
            }
        }
    }

    /// Where this one may push something new, for each server.
    pub(crate) async fn spaces(&self, id: ServerId, who: &For) -> Outcome<Vec<Space>> {
        let (_, remote) = self.remote(id).await?;
        let found: huxflux_commonartifacts::Page<Space> = remote.get(&["spaces"], who).await?;
        Ok(found.items.into_iter().filter(|space| space.can_push).collect())
    }
}

fn refused(obstacle: &Obstacle) -> Trouble {
    Trouble::Here(Error::invalid("too_large", format!("The other server has smaller limits. {obstacle}")))
}

/// For the agent, never in the words of the server.
fn why(trouble: &Trouble) -> String {
    match trouble {
        Trouble::Refused(Code::Conflict) => {
            "Someone has published a newer version there. Ask the user what to do.".into()
        }
        Trouble::Refused(Code::NotAllowed | Code::NotFound) => "It doesn't let you do this there.".into(),
        Trouble::Refused(Code::NotSignedIn) => "The user has to sign in there again.".into(),
        Trouble::Refused(Code::Gone) => "It was deleted there.".into(),
        Trouble::Refused(..) | Trouble::Broken(_) | Trouble::Unavailable => "It didn't accept it.".into(),
        Trouble::Here(error) => error.message().into(),
    }
}
