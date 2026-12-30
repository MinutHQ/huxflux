use huxflux_jira::Jira;
use huxflux_linear::Linear;
use huxflux_store::Clock;
use huxflux_trackers::Trackers;

/// Those that come with Huxflux. Nothing is asked before the user connects one.
pub fn built_in_trackers() -> anyhow::Result<Trackers> {
    let failed = |error: huxflux_kernel::Error| anyhow::anyhow!("{error}");
    let linear = Linear::new(Clock::default()).map_err(failed)?;
    let jira = Jira::new(Clock::default()).map_err(failed)?;
    Ok(Trackers::new(vec![Box::new(linear), Box::new(jira)]))
}
