use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use huxflux_kernel::{AgentId, MachineId, Result, Service};
use huxflux_machines::Listener;
use huxflux_plugins::{
    Approval, Limited, Limits, Manifest, Plugin, PluginCopy, PluginId, Plugins, PluginsService, Start,
    Timing, add_plugin, approve_plugin, plugin,
};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::RunnerEvent;
use huxflux_store::Tx;
use huxflux_testkit::Hub;
use huxflux_tools::{AddedCall, Outside};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio_util::sync::{CancellationToken, DropGuard};

struct Nothing;

impl Listener for Nothing {
    fn received(&self, _: &mut Tx<'_>, _: MachineId, _: &RunnerEvent) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn hub() -> Hub {
    let migrations = [huxflux_policy::MIGRATIONS, huxflux_tools::MIGRATIONS, huxflux_plugins::MIGRATIONS];
    huxflux_testkit::hub(&migrations, Nothing)
}

fn subject() -> Subject {
    Subject { agent: AgentId::generate(), project: None }
}

pub(crate) fn agent() -> Caller {
    Caller::Agent(subject())
}

pub(crate) fn id(text: &str) -> PluginId {
    text.parse().unwrap()
}

/// What `plugin.toml` says for a plugin with this name, which wants these hosts and has these tools.
pub(crate) fn about(name: &str, hosts: &str, tools: &[&str], wants: &str) -> String {
    let tools = tools.iter().map(|tool| format!("[[tools]]\nname = \"{tool}\"\ndescription = \"Helps.\"\n"));
    format!(
        "id = \"acme.{name}\"\nname = \"{name}\"\nversion = \"1\"\nprotocol = 1\n\
         server.command = [\"python3\", \"plugin.py\", \"{wants}\"]\npermissions.network = [{hosts}]\n{}",
        tools.collect::<String>()
    )
}

pub(crate) fn copy(copy: &str, about: &str) -> PluginCopy {
    PluginCopy { origin: "/a".into(), copy: copy.into(), manifest: Manifest::parse(about).unwrap() }
}

pub(crate) async fn add(hub: &Hub, copy: PluginCopy) -> Result<PluginId> {
    hub.store.write(move |tx| add_plugin(tx, Caller::User, copy)).await
}

pub(crate) async fn approve(hub: &Hub, name: &str, copy: &str) -> Result<()> {
    let (id, approval) = (id(name), Approval { copy: copy.into(), audience: None });
    hub.store.write(move |tx| approve_plugin(tx, Caller::User, &id, &approval)).await
}

pub(crate) async fn shown(hub: &Hub, name: &str) -> Plugin {
    let id = id(name);
    hub.store.read(move |connection| plugin(connection, &id)).await.unwrap()
}

/// Starts programs as they are, to test everything else.
struct Free;

#[async_trait::async_trait]
impl Limits for Free {
    async fn limit(&self, start: Start) -> Result<Limited> {
        let mut environment = start.environment;
        environment.insert("PATH".into(), std::env::var("PATH").unwrap());
        let mut command = start.command.into_iter();
        let program = command.next().unwrap().into();
        Ok(Limited { program, arguments: command.collect(), environment, keep: Box::new(()) })
    }
}

/// Plugins with their real programs.
pub(crate) struct Running {
    pub(crate) hub: Hub,
    pub(crate) plugins: Plugins,
    pub(crate) place: TempDir,
    _stop: DropGuard,
}

impl Running {
    pub(crate) fn start() -> Self {
        let (hub, place) = (hub(), tempfile::tempdir().unwrap());
        let timing = Timing { start: Duration::from_secs(5), stop: Duration::from_millis(500), failures: 2 };
        let plugins =
            Plugins::new(hub.store.clone(), place.path().join("hub/plugins"), Arc::new(Free), timing);
        let (stop, service) = (CancellationToken::new(), Box::new(PluginsService(plugins.clone())));
        tokio::spawn(service.run(stop.clone()));
        Self { hub, plugins, place, _stop: stop.drop_guard() }
    }

    /// A folder with a plugin, as its author has it.
    pub(crate) fn folder(&self, name: &str, about: &str) -> PathBuf {
        let folder = self.place.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("plugin.toml"), about).unwrap();
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/plugin.py");
        fs::copy(program, folder.join("plugin.py")).unwrap();
        folder
    }

    /// Adds a plugin from its folder and returns its copy.
    pub(crate) async fn add(&self, folder: &Path) -> String {
        let copied = self.plugins.copy(folder.to_str().unwrap().into()).await.unwrap();
        add(&self.hub, copied.new.clone()).await.unwrap();
        copied.new.copy.clone()
    }

    pub(crate) async fn install(&self, name: &str, about: &str) {
        let copy = self.add(&self.folder(name, about)).await;
        approve(&self.hub, &format!("acme.{name}"), &copy).await.unwrap();
        // The service does this too, at its own time.
        self.plugins.follow().await.unwrap();
    }

    /// Waits until the plugin is as wanted.
    pub(crate) async fn until(&self, name: &str, is_so: impl Fn(&Plugin) -> bool) -> Plugin {
        let mut events = self.hub.store.subscribe();
        let waiting = async {
            loop {
                let plugin = shown(&self.hub, name).await;
                if is_so(&plugin) {
                    return plugin;
                }
                events.recv().await.ok();
            }
        };
        tokio::time::timeout(Duration::from_secs(30), waiting).await.expect("the plugin never got there")
    }

    pub(crate) async fn call(&self, plugin: &str, tool: &str, arguments: Value) -> Result<String, String> {
        let (source, name) = (plugin.to_owned(), tool.to_owned());
        let call = AddedCall { source, name, arguments, agent: subject() };
        self.plugins.answer(call).await.map_err(|error| error.message().into())
    }
}

pub(crate) fn nothing() -> Value {
    json!({})
}
