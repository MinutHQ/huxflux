use huxflux_kernel::{ConnectRequestId, Result, hash_secret};
use rusqlite::Connection;

use crate::{
    access_connect_model::{ConnectPage, ConnectRequest, MOST_REQUESTS, Waiting, connect_request_not_found},
    access_connect_store as store,
};

/// What waits for the user. One that is too late is gone from here within moments.
pub fn connect_requests(connection: &Connection) -> Result<Vec<ConnectRequest>> {
    let all = store::all(connection)?.into_iter();
    Ok(all.filter(Waiting::is_open).map(|one| one.request).collect())
}

/// Ask this before loading anything for a stranger.
pub fn can_ask_to_connect(connection: &Connection) -> Result<bool> {
    Ok(store::count(connection)? < MOST_REQUESTS)
}

/// `page` is the secret in the address of the page.
pub fn connect_page(connection: &Connection, page: &str, now_ms: i64) -> Result<ConnectPage> {
    let found = store::of_page(connection, &hash_secret(page))?;
    Ok(match found.filter(|one| now_ms < one.request.ends_at_ms) {
        Some(one) if one.is_declined => ConnectPage::Declined(one.back("error", "access_denied")),
        Some(one) if one.waits(now_ms) => ConnectPage::Waiting { request: one.request, code: one.code },
        Some(one) if !one.is_given => ConnectPage::Allowed,
        _ => ConnectPage::Over,
    })
}

pub(crate) fn waiting(connection: &Connection, id: ConnectRequestId, now_ms: i64) -> Result<Waiting> {
    let found = store::all(connection)?.into_iter().find(|one| one.request.id == id && one.waits(now_ms));
    found.ok_or_else(connect_request_not_found)
}

/// When `end_connect_requests` has something to do.
pub fn next_connect_end(connection: &Connection) -> Result<Option<i64>> {
    Ok(store::all(connection)?.iter().map(|one| one.request.ends_at_ms).min())
}
