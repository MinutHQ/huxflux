use huxflux_agents::tell_agent;
use huxflux_artifacts::set_home_rights;
use huxflux_commonartifacts::Rights;
use huxflux_kernel::Result;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    exchange_model::Link,
    exchange_pushes_model::{Push, wait_ms},
    exchange_pushes_store as pushes, exchange_store as store,
};

/// What became of a push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pushed {
    /// It is there, with this ID and as this version.
    There { remote: String, version: String },
    /// The server can't be reached. The next try may work.
    NotYet,
    /// Another try would end the same way. The text is for the agent.
    Refused(String),
}

pub(crate) fn finish_push(tx: &mut Tx<'_>, push: &Push, result: Pushed) -> Result<()> {
    if pushes::push(tx.connection(), &push.key)?.is_none() {
        return Ok(());
    }
    let topic = format!("artifact:{}", push.artifact);
    let news = match result {
        Pushed::There { remote, version } => {
            let link = Link { artifact: push.artifact, server: push.server, remote, synced: version };
            store::save_link(tx.connection(), &link)?;
            if push.space.is_some() {
                // From now on, what comes back from there is under the rules of that home.
                match set_home_rights(tx, push.artifact, &Rights::default()) {
                    Err(error) if error.code() == "artifact_not_found" => {}
                    set => set?,
                }
            }
            tx.publish(NewEvent {
                topic: topic.clone(),
                kind: "artifact.pushed",
                actor: Some(push.agent.map_or_else(|| "user".into(), |agent| agent.to_string())),
                data: json!({ "id": push.artifact, "server": push.server, "version": push.version }),
            })?;
            format!("Version {} of your artifact has arrived on the other server.", push.version)
        }
        Pushed::NotYet => {
            let failures = push.failures + 1;
            if push.agent.is_none() {
                // The user hears it at once and can try again, with the same key.
                return Ok(());
            }
            if let Some(wait) = wait_ms(failures) {
                let due_at_ms = tx.now().as_millisecond() + wait;
                return pushes::plan(tx.connection(), &push.key, failures, due_at_ms);
            }
            "The other server couldn't be reached for hours, so your artifact wasn't sent.".into()
        }
        Pushed::Refused(why) => format!("Your artifact wasn't sent to the other server. {why}"),
    };
    pushes::remove(tx.connection(), &push.key)?;
    if let Some(agent) = push.agent {
        tell_agent(tx, agent, topic, news)?;
    }
    Ok(())
}
