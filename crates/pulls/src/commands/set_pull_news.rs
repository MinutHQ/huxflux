use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    pulls_events::PullEvent,
    pulls_news::PullNews,
    pulls_news_store::{pull_news, save_pull_news},
};

/// Applies to what comes from now on. What was held back stays with the pull request, for the user to pass on.
pub fn set_pull_news(tx: &mut Tx<'_>, caller: Caller, new: PullNews) -> Result<()> {
    caller.require_user()?;
    if pull_news(tx.connection())? == new {
        return Ok(());
    }
    save_pull_news(tx.connection(), &new)?;
    tx.publish(NewEvent::new("pull-news", Some(caller.name()), &PullEvent::NewsChanged(new))?)
}
