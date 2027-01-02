//! The tools of all features, which agents get.

use huxflux_exchange::Exchange;
use huxflux_files::Files;
use huxflux_machines::Live;
use huxflux_tools::Tool;

pub(crate) fn own_tools(live: &Live, files: &Files, exchange: &Exchange) -> Vec<Box<dyn Tool>> {
    let mut tools = huxflux_tasks::tools(huxflux_projects::may_start);
    let artifacts = huxflux_artifacts::tools(live, files).into_iter();
    tools.extend(artifacts.map(|tool| huxflux_exchange::with_homes(tool, exchange)));
    tools.extend(huxflux_exchange::tools(exchange));
    tools.extend(huxflux_projects::tools());
    tools.extend(huxflux_agents::tools());
    tools.extend(huxflux_sites::tools());
    tools
}

#[cfg(test)]
mod tests {
    use huxflux_agents::is_active;
    use huxflux_files::Limits;
    use huxflux_store::Store;
    use huxflux_tools::{Role, Tools};
    use huxflux_web::Web;

    use super::*;

    fn described(role: Role) -> Vec<String> {
        let folder = tempfile::tempdir().unwrap();
        let files = Files::open(folder.path(), Limits::default()).unwrap();
        let (store, _service) = Store::open(&folder.path().join("hub.db"), &[]).unwrap();
        let exchange = Exchange::new(Web::new(store), files.clone()).unwrap();
        let tools = Tools::new(own_tools(&Live::default(), &files, &exchange), is_active).unwrap();
        tools.definitions(role).map(|tool| tool.described().to_string()).collect()
    }

    /// They are off until another server is connected, and until a page saves something.
    const WHEN_NEEDED: [&str; 2] = [r#""name":"push_artifact""#, r#""name":"artifact_data""#];

    /// Every conversation of every worker pays for these. A token is about four characters.
    #[test]
    fn the_tools_of_every_worker_cost_less_than_a_thousand_tokens() {
        for (role, most) in [(Role::Worker, 4000), (Role::Leader, 8000)] {
            let (optional, always): (Vec<_>, Vec<_>) = described(role)
                .into_iter()
                .partition(|tool| WHEN_NEEDED.iter().any(|name| tool.contains(name)));
            assert_eq!(optional.len(), WHEN_NEEDED.len());
            let size = |tools: &[String]| tools.iter().map(String::len).sum::<usize>();
            assert!(size(&always) < most, "{role:?}: {} characters", size(&always));
            assert!(size(&optional) < 1000, "{role:?}: {} characters more", size(&optional));
        }
    }

    /// They come before everything else, so a model reads the whole conversation again if they vary.
    #[test]
    fn the_tools_are_the_same_in_every_conversation() {
        let (worker, leader) = (described(Role::Worker), described(Role::Leader));
        assert_eq!(described(Role::Worker), worker);
        assert_eq!(described(Role::Leader), leader);
        let shared: Vec<_> = leader.iter().filter(|tool| worker.contains(tool)).cloned().collect();
        assert_eq!(shared, worker, "a new leader keeps its tools as they were, in the same order");
    }
}
