use huxflux_kernel::{Result, Token, hash_secret};
use huxflux_store::Tx;
use url::Url;

use crate::access_connect_store as store;

/// The user has allowed it, so the browser goes back with a code that the system trades for tokens. Works once.
pub fn give_grant(tx: &mut Tx<'_>, page: &str) -> Result<Option<Url>> {
    let now_ms = tx.now().as_millisecond();
    let found = store::of_page(tx.connection(), &hash_secret(page))?;
    let can_go = |one: &crate::access_connect_model::Waiting| {
        one.connection.is_some() && !one.is_given && now_ms < one.request.ends_at_ms
    };
    let Some(one) = found.filter(can_go) else { return Ok(None) };
    let grant = Token::generate("grant")?;
    store::give(tx.connection(), one.request.id, &grant.hash())?;
    Ok(Some(one.back("code", grant.reveal())))
}
