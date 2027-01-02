use huxflux_decisions::Deciders;
use huxflux_jev::Jev;

/// Those that come with Huxflux. Nothing is asked before the user connects one.
pub fn built_in_deciders() -> anyhow::Result<Deciders> {
    let failed = |error: huxflux_kernel::Error| anyhow::anyhow!("{error}");
    Ok(Deciders::new(vec![Box::new(Jev::own().map_err(failed)?), Box::new(Jev::hosted().map_err(failed)?)]))
}
