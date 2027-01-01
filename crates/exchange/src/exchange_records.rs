//! What a page of an artifact saves, wherever the artifact has its home.

use std::time::Duration;

use huxflux_artifacts::{
    RecordChange, Visitor, add_record, change_record, records, remove_record, rights_of, user_here,
};
use huxflux_commonartifacts::{Description, NewRecord, Page, Record, RecordChanges, Rights};
use huxflux_kernel::ArtifactId;
use reqwest::Method;
use serde::{Serialize, de::DeserializeOwned, de::IgnoredAny};
use serde_json::Value;

use crate::{
    exchange_model::Link,
    exchange_news::{Since, news},
    exchange_remote::{Extra, For, Remote},
    exchange_servers::Exchange,
    exchange_trouble::{Outcome, Trouble},
};

/// Shorter than what an app waits for any answer of the hub.
const LONGEST_WAIT: Duration = Duration::from_secs(20);

/// Who asks: here, and at a home elsewhere.
#[derive(Clone, Debug)]
pub(crate) struct Asks {
    pub(crate) here: Visitor,
    pub(crate) there: For,
}

impl Asks {
    pub(crate) const USER: Self = Self { here: Visitor::USER, there: For::Person };
}

/// One collection of one artifact.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) artifact: ArtifactId,
    pub(crate) collection: String,
}

/// What a page needs to know before anything else.
#[derive(Debug, Serialize)]
pub(crate) struct Start {
    pub(crate) can: Rights,
    pub(crate) me: Myself,
}

#[derive(Debug, Serialize)]
pub(crate) struct Myself {
    pub(crate) id: String,
    pub(crate) name: String,
}

const NOTHING: Option<&()> = None;

impl Exchange {
    /// Its home elsewhere, if it has one.
    async fn there(&self, artifact: ArtifactId) -> Outcome<Option<(Remote, Link)>> {
        let Some(link) = self.link(artifact).await? else { return Ok(None) };
        let (server, remote) = self.remote(link.server).await?;
        server.needs(Description::DATA)?;
        Ok(Some((remote, link)))
    }

    pub(crate) async fn start_page(&self, artifact: ArtifactId) -> Outcome<Start> {
        if self.link(artifact).await?.is_none() {
            let read = self.web.store.read(move |connection| {
                let can = rights_of(connection, &Visitor::USER, artifact)?;
                Ok((can, user_here(connection, artifact)?))
            });
            let (can, me) = read.await?;
            return Ok(Start { can, me: Myself { id: me.id, name: me.name } });
        }
        let home = self.look(artifact).await?;
        let (server, _) = self.remote(home.server).await?;
        server.needs(Description::DATA)?;
        let id = home.me.ok_or(Trouble::Broken("it doesn't say who the user is."))?;
        Ok(Start { can: home.can, me: Myself { id, name: server.person_name } })
    }

    pub(crate) async fn list_records(
        &self,
        asks: &Asks,
        place: Place,
        cursor: Option<String>,
    ) -> Outcome<Page<Record>> {
        if let Some((remote, link)) = self.there(place.artifact).await? {
            let query = cursor.map(|cursor| ("cursor", cursor)).into_iter().collect();
            let extra = Extra { query, ..Extra::default() };
            return ask(&remote, Method::GET, (&link, &place, &[]), asks, NOTHING, extra).await;
        }
        let (here, Place { artifact, collection }) = (asks.here.clone(), place);
        let read = self
            .web
            .store
            .read(move |connection| records(connection, &here, artifact, &collection, cursor.as_deref()));
        Ok(read.await?)
    }

    pub(crate) async fn record_news(
        &self,
        asks: &Asks,
        place: &Place,
        since: Since,
    ) -> Outcome<RecordChanges> {
        let Since { after, wait } = since;
        let wait = wait.min(LONGEST_WAIT);
        if let Some((remote, link)) = self.there(place.artifact).await? {
            let query = vec![("after", after), ("wait", wait.as_secs().to_string())];
            let extra = Extra { query, wait, ..Extra::default() };
            return ask(&remote, Method::GET, (&link, place, &["changes"]), asks, NOTHING, extra).await;
        }
        Ok(news(&self.web, &asks.here, place.artifact, &place.collection, Since { after, wait }).await?)
    }

    /// The same `key` again adds nothing.
    pub(crate) async fn add_record(
        &self,
        asks: &Asks,
        place: Place,
        value: Value,
        key: String,
    ) -> Outcome<Record> {
        if let Some((remote, link)) = self.there(place.artifact).await? {
            let extra = Extra { key: Some(key), ..Extra::default() };
            let new = NewRecord { value };
            return ask(&remote, Method::POST, (&link, &place, &[]), asks, Some(&new), extra).await;
        }
        let (here, Place { artifact, collection }) = (asks.here.clone(), place);
        let work = self.web.store.write(move |tx| add_record(tx, &here, artifact, &collection, value, &key));
        Ok(work.await?.0)
    }

    pub(crate) async fn change_record(
        &self,
        asks: &Asks,
        place: Place,
        change: RecordChange,
    ) -> Outcome<Record> {
        if let Some((remote, link)) = self.there(place.artifact).await? {
            let extra = Extra { rev: Some(change.rev), ..Extra::default() };
            let (path, new) = ([change.record.as_str()], NewRecord { value: change.value });
            return ask(&remote, Method::PUT, (&link, &place, &path), asks, Some(&new), extra).await;
        }
        let (here, Place { artifact, collection }) = (asks.here.clone(), place);
        let work = self.web.store.write(move |tx| change_record(tx, &here, artifact, &collection, change));
        Ok(work.await?)
    }

    pub(crate) async fn remove_record(&self, asks: &Asks, place: Place, record: String) -> Outcome<()> {
        if let Some((remote, link)) = self.there(place.artifact).await? {
            let path = [record.as_str()];
            let IgnoredAny =
                ask(&remote, Method::DELETE, (&link, &place, &path), asks, NOTHING, Extra::default()).await?;
            return Ok(());
        }
        let (here, Place { artifact, collection }) = (asks.here.clone(), place);
        Ok(self.web.store.write(move |tx| remove_record(tx, &here, artifact, &collection, &record)).await?)
    }
}

async fn ask<T: DeserializeOwned>(
    remote: &Remote,
    method: Method,
    (link, place, more): (&Link, &Place, &[&str]),
    asks: &Asks,
    content: Option<&(impl Serialize + Sync)>,
    extra: Extra,
) -> Outcome<T> {
    let path = [&["artifacts", link.remote.as_str(), "data", place.collection.as_str()], more].concat();
    remote.send(method, &path, &asks.there, content, extra).await
}
