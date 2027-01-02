use huxflux_kernel::{ConnectionId, Result, Token, hash_secret};
use huxflux_store::Tx;
use url::Url;

use crate::{
    access_connect_model::{ACCESS_TOKEN_MS, REFRESH_TOKEN_MS, SignIn, Tokens},
    access_connect_store as store,
    commands::revoke_tokens::sign_out,
};

/// What a system shows to get its tokens.
#[derive(Clone, Copy, Debug)]
pub struct Trade<'a> {
    pub grant: &'a str,
    pub client: &'a str,
    /// The same as in the beginning.
    pub redirect: Option<&'a str>,
    /// The secret behind the `challenge`.
    pub verifier: &'a str,
    pub audience: Option<&'a str>,
}

/// `None` if anything doesn't fit. A grant that comes a second time was stolen, so then all of its tokens end.
pub fn trade_grant(tx: &mut Tx<'_>, trade: Trade<'_>) -> Result<Option<Tokens>> {
    let now_ms = tx.now().as_millisecond();
    let found = store::of_grant(tx.connection(), &hash_secret(trade.grant))?;
    let Some((one, connection)) = found.and_then(|one| one.connection.map(|connection| (one, connection)))
    else {
        return Ok(None);
    };
    if one.is_used {
        sign_out(tx, connection)?;
        return Ok(None);
    }
    let fits = one.client == trade.client
        && one.challenge == hash_secret(trade.verifier)
        && trade.redirect.is_none_or(|redirect| Url::parse(redirect).ok().as_ref() == Some(&one.redirect))
        && trade.audience.is_none_or(|audience| audience == one.audience)
        && now_ms < one.request.ends_at_ms;
    if !fits {
        return Ok(None);
    }
    store::mark_used(tx.connection(), one.request.id)?;
    let family = Token::generate("refresh")?;
    let sign_in = SignIn {
        connection,
        client: one.client,
        audience: one.audience,
        refresh_hash: String::new(),
        refresh_ends_at_ms: 0,
    };
    issue(tx, sign_in, family.reveal()).map(Some)
}

/// A new pair. The refresh token from before stops, and an access token works until it ends by itself.
pub(crate) fn issue(tx: &mut Tx<'_>, one: SignIn, family: &str) -> Result<Tokens> {
    let (now_ms, connection): (i64, ConnectionId) = (tx.now().as_millisecond(), one.connection);
    let access = Token::generate("access")?;
    let refresh = format!("{family}.{}", Token::generate("part")?.reveal());
    let refresh_hash = hash_secret(&refresh);
    let one = SignIn { refresh_hash, refresh_ends_at_ms: now_ms + REFRESH_TOKEN_MS, ..one };
    store::save_sign_in(tx.connection(), &one, &hash_secret(family))?;
    store::add_token(tx.connection(), &access.hash(), connection, (now_ms, now_ms + ACCESS_TOKEN_MS))?;
    Ok(Tokens { connection, access: access.reveal().to_owned(), refresh })
}
