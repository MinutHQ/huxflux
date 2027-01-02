use huxflux_kernel::{ConnectRequestId, Error, ErrorKind, Result, Token, harmless_name};
use huxflux_store::{NewEvent, Tx};

use crate::{
    access_connect_model::{ConnectRequest, NewConnectRequest, TO_ALLOW_MS},
    access_connect_queries::can_ask_to_connect,
    access_connect_store,
    access_events::AccessEvent,
    access_secrets::new_short_code,
};

/// Another system asks, and the user decides in an app. Anybody can do this. Returns the secret of the page that waits.
pub fn ask_to_connect(tx: &mut Tx<'_>, new: &NewConnectRequest) -> Result<(ConnectRequestId, String)> {
    if !can_ask_to_connect(tx.connection())? {
        let text = "Too many systems ask at the moment. Try again in a few minutes.";
        return Err(Error::new(ErrorKind::Limited, "too_many_connect_requests", text));
    }
    let (now_ms, id) = (tx.now().as_millisecond(), ConnectRequestId::generate());
    let request = ConnectRequest {
        id,
        name: harmless_name(&new.name),
        picture: new.picture,
        address: new.address.clone(),
        returns_to: new.redirect.host_str().unwrap_or_default().into(),
        asked_at_ms: now_ms,
        ends_at_ms: now_ms + TO_ALLOW_MS,
    };
    let page = Token::generate("page")?;
    access_connect_store::add(tx.connection(), &request, new, &new_short_code()?, &page.hash())?;
    tx.publish(NewEvent::new(format!("connect-request:{id}"), None, &AccessEvent::ConnectAsked(request))?)?;
    Ok((id, page.reveal().to_owned()))
}
