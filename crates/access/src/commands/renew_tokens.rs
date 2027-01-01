use huxflux_kernel::{Result, hash_secret};
use huxflux_store::Tx;

use crate::{
    access_connect_model::Tokens,
    access_connect_store as store,
    commands::{revoke_tokens::sign_out, trade_grant::issue},
};

/// `None` if anything doesn't fit. Each refresh token works once. If an old one comes back, somebody has stolen one.
/// Nobody can tell who, so all lose their access, and the system has to ask the user again.
pub fn renew_tokens(
    tx: &mut Tx<'_>,
    refresh: &str,
    client: &str,
    audience: Option<&str>,
) -> Result<Option<Tokens>> {
    let Some((family, _)) = refresh.split_once('.') else { return Ok(None) };
    let Some(one) = store::sign_in(tx.connection(), &hash_secret(family))? else { return Ok(None) };
    if one.refresh_hash != hash_secret(refresh) {
        sign_out(tx, one.connection)?;
        return Ok(None);
    }
    let is_over = one.refresh_ends_at_ms <= tx.now().as_millisecond();
    if is_over || one.client != client || audience.is_some_and(|audience| audience != one.audience) {
        return Ok(None);
    }
    issue(tx, one, family).map(Some)
}
