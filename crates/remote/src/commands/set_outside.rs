use huxflux_kernel::{Error, Result, is_protected};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;
use url::Url;

use crate::{
    remote_outside_model::{Setting, USUAL_ISSUER},
    remote_outside_store as outside, remote_store,
};

pub(crate) const OUTSIDE_SET: &str = "remote.outside_set";

/// Lets agents outside come to a web address of this hub, or ends that at once. `issuer` gives out its certificates.
/// Turning it on again also tries again at once to get one.
pub fn set_outside(tx: &mut Tx<'_>, caller: Caller, is_on: bool, issuer: Option<&str>) -> Result<()> {
    caller.require_user()?;
    if is_on && remote_store::relay(tx.connection())?.is_none() {
        return Err(Error::conflict("no_relay", "Choose a relay first."));
    }
    let before = outside::setting(tx.connection())?;
    let issuer = match issuer {
        Some(issuer) => Url::parse(issuer).ok().filter(is_protected).ok_or_else(|| {
            Error::invalid("invalid_issuer", "The address of the issuer must start with https.")
        })?,
        None => match &before {
            Some(before) => before.issuer.clone(),
            None => Url::parse(USUAL_ISSUER).map_err(Error::internal)?,
        },
    };
    let same = before.filter(|before| before.issuer == issuer);
    let (account, failures) = same.map(|before| (before.account, before.failures)).unwrap_or_default();
    let setting = Setting { is_on, issuer, account, failures, problem: None, again_at_ms: None };
    outside::save_setting(tx.connection(), &setting)?;
    tx.publish(NewEvent {
        topic: "remote".into(),
        kind: OUTSIDE_SET,
        actor: Some(caller.name()),
        data: json!({ "on": is_on }),
    })
}
