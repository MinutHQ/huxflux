use huxflux_kernel::Result;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    connections_callbacks_store,
    connections_model::{Kind, Progress, Request, State},
    connections_queries::now,
    connections_store,
};

/// A request has something new. Others can't see this event, because its topic is the connection's.
pub const REQUEST_CHANGED: &str = "request.changed";

/// Saves how every open request stands, and tells whoever follows it what is new.
pub fn refresh(tx: &mut Tx<'_>) -> Result<()> {
    for request in connections_store::open(tx.connection(), None)? {
        let before = (request.state, request.told.clone());
        let Progress { request, state, told, .. } = now(tx.connection(), request)?;
        if before == (state, told.clone()) {
            continue;
        }
        let news = news(before.0, state, request.kind, told.needs_user && !before.1.needs_user);
        let changed_at_ms = tx.now().as_millisecond();
        let request = Request { state, told, changed_at_ms, ..request };
        connections_store::save(tx.connection(), &request)?;
        connections_callbacks_store::changed(tx.connection(), request.id, changed_at_ms)?;
        for kind in [Some(REQUEST_CHANGED), news].into_iter().flatten() {
            tx.publish(NewEvent {
                topic: format!("connection:{}", request.connection),
                kind,
                actor: None,
                data: json!({ "request": request.id, "state": state, "title": request.title }),
            })?;
        }
    }
    Ok(())
}

/// For those who follow everything of a connection rather than one request.
fn news(before: State, now: State, kind: Kind, needs_user: bool) -> Option<&'static str> {
    match (now, kind) {
        _ if before == now && !needs_user => None,
        (State::InputRequired, _) => Some("request.needs_input"),
        (State::Completed, Kind::Project) => Some("project.completed"),
        (State::Completed | State::Failed | State::Cancelled, _) => Some("request.finished"),
        (State::Working, Kind::Project) if needs_user => Some("project.blocked"),
        (State::Working, _) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_matters_is_news() {
        use State::{Cancelled, Completed, Failed, InputRequired, Working};
        for (before, now, kind, needs_user, expected) in [
            (Working, Completed, Kind::Worker, false, Some("request.finished")),
            (InputRequired, Failed, Kind::Task, false, Some("request.finished")),
            (Working, Cancelled, Kind::Project, false, Some("request.finished")),
            (Working, Completed, Kind::Project, false, Some("project.completed")),
            (Working, InputRequired, Kind::Project, false, Some("request.needs_input")),
            (InputRequired, Working, Kind::Worker, false, None),
            (Working, Working, Kind::Project, true, Some("project.blocked")),
            (Working, Working, Kind::Worker, true, None),
            (Working, Working, Kind::Project, false, None),
        ] {
            assert_eq!(news(before, now, kind, needs_user), expected, "{before:?} {now:?} {kind:?}");
        }
    }
}
