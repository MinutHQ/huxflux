//! Sandboxes at a cloud service that a plugin asks for. What is wanted and paid for is decided in `sandboxes`.

use std::{path::PathBuf, time::Duration};

use huxflux_kernel::{Error, MachineId, Result, SandboxId};
use huxflux_plugins::{Fault, Manifest, PluginId, Plugins, SandboxesEntry};
use huxflux_protocol::{Host, Isolation, NO_SECRET, Network};
use huxflux_sandboxes::{Abilities, Blueprint, FILES_LOST, Found, SandboxKind, Surroundings, WayHome};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::hub_surroundings::Around;

/// A new machine has to start, and gets the runner's programs.
const TO_START: Duration = Duration::from_mins(5);
const PATIENCE: Duration = Duration::from_mins(1);

/// What sandboxes elsewhere get from this hub.
#[derive(Clone, Debug, Default)]
pub struct Supplies {
    /// Has `huxflux` and `hux`, for Linux.
    pub programs: PathBuf,
    /// The services of all known coding agents, because any of them can work there.
    pub harnesses: Vec<Host>,
}

/// The same for all plugins.
#[derive(Clone)]
pub(crate) struct Given {
    pub(crate) plugins: Plugins,
    pub(crate) supplies: Supplies,
    /// Marks what this hub made, because several hubs can use one account.
    pub(crate) mark: String,
    pub(crate) around: Around,
}

pub(crate) struct PluginSandbox {
    id: PluginId,
    about: SandboxesEntry,
    given: Given,
}

#[derive(Deserialize)]
struct Listed {
    sandboxes: Vec<One>,
}

#[derive(Deserialize)]
struct One {
    id: String,
    is_running: bool,
    since_ms: Option<i64>,
}

impl PluginSandbox {
    pub(crate) fn new(manifest: &Manifest, given: &Given) -> Option<Self> {
        Some(Self { id: manifest.id.clone(), about: manifest.sandboxes.clone()?, given: given.clone() })
    }

    async fn ask(&self, method: &str, mut params: Value, patience: Duration) -> Result<Value> {
        if let Some(params) = params.as_object_mut() {
            params.insert("mark".into(), self.given.mark.clone().into());
        }
        let method = format!("sandboxes/{method}");
        let answer = self.given.plugins.request(&self.id, &method, params, patience).await;
        answer.map_err(|fault| Error::conflict(code_of(&fault), fault.text()))
    }

    fn order(&self, blueprint: &Blueprint, home: &WayHome) -> Value {
        let Blueprint { id, name, image, limits, credentials, ends_at_ms, .. } = blueprint;
        let network = network(&limits.network, &home.hub.host, &self.given.supplies.harnesses);
        let mut environment = Map::new();
        for (used, _) in credentials {
            environment.extend(used.variables.iter().map(|name| (name.clone(), NO_SECRET.into())));
        }
        let credentials: Vec<_> = credentials
            .iter()
            .map(
                |(used, header)| json!({ "hosts": used.hosts, "header": header.name, "value": header.value }),
            )
            .collect();
        json!({
            "id": id, "name": name, "image": image, "ends_at_ms": ends_at_ms,
            "network": network, "credentials": credentials, "environment": environment,
            "programs": self.given.supplies.programs,
            "version": env!("CARGO_PKG_VERSION"),
            "code": home.code.as_ref().map(huxflux_kernel::Token::reveal),
            "script": script(&home.hub.address, name),
        })
    }
}

#[async_trait::async_trait]
impl SandboxKind for PluginSandbox {
    fn name(&self) -> &str {
        self.id.as_str()
    }

    fn title(&self) -> &str {
        &self.about.name
    }

    fn abilities(&self) -> Abilities {
        Abilities {
            isolation: Isolation::CloudSandbox,
            can: self.about.can.clone(),
            longest_minutes: Some(self.about.longest_minutes),
        }
    }

    async fn check(&self) -> Result<(), String> {
        for name in ["huxflux", "hux"] {
            let path = self.given.supplies.programs.join(name);
            if !is_for_linux(&path).await {
                return Err(format!("Sandboxes need {name} for Linux, but {} isn't that.", path.display()));
            }
        }
        self.ask("check", json!({}), PATIENCE).await.map_err(|error| error.message().to_owned())?;
        // Any machine has the same way, except for its pass.
        self.given.around.door(MachineId::generate()).await.map(drop)
    }

    async fn start(&self, blueprint: &Blueprint) -> Result<()> {
        let home = blueprint.home.as_ref();
        let home =
            home.ok_or_else(|| Error::conflict("hub_out_of_reach", "This sandbox got no way to the hub."))?;
        self.ask("start", self.order(blueprint, home), TO_START).await.map(drop)
    }

    async fn stop(&self, id: SandboxId) -> Result<()> {
        self.ask("stop", json!({ "id": id }), PATIENCE).await.map(drop)
    }

    async fn remove(&self, id: SandboxId) -> Result<()> {
        self.ask("remove", json!({ "id": id }), PATIENCE).await.map(drop)
    }

    /// Fails if any part can't be read, because what is missing here is made again.
    async fn list(&self) -> Result<Vec<Found>> {
        let wrong = |problem: String| {
            Error::conflict("sandbox_failed", format!("The plugin's list can't be used: {problem}."))
        };
        let listed = self.ask("list", json!({}), PATIENCE).await?;
        let Listed { sandboxes } =
            serde_json::from_value(listed).map_err(|error| wrong(error.to_string()))?;
        let read = |One { id, is_running, since_ms }| {
            let id = id.parse().map_err(|_| wrong(format!("{id} isn't an ID")))?;
            Ok(Found { id, is_running, since_ms })
        };
        sandboxes.into_iter().map(read).collect()
    }
}

fn code_of(fault: &Fault) -> &'static str {
    match fault {
        Fault::Refused { data, .. } if data["kind"] == FILES_LOST => FILES_LOST,
        _ => "sandbox_failed",
    }
}

/// The only places to open, or `null` for all. Its runner and its agents could not work without the hub and `harnesses`.
fn network(wanted: &Network, hub: &Host, harnesses: &[Host]) -> Value {
    let hosts = match wanted {
        Network::Everything => return Value::Null,
        Network::Nothing => &[],
        Network::Hosts(hosts) => hosts.as_slice(),
    };
    json!([hub].into_iter().chain(harnesses).chain(hosts).collect::<Vec<_>>())
}

async fn is_for_linux(path: &std::path::Path) -> bool {
    use tokio::io::AsyncReadExt;
    let mut start = [0; 4];
    let read = async { tokio::fs::File::open(path).await?.read_exact(&mut start).await };
    read.await.is_ok() && start == *b"\x7fELF"
}

/// Runs in its own folder next to the programs. Starts the runner again whenever it ends, and ends the one before.
fn script(hub: &str, name: &str) -> String {
    let (hub, name) = (quoted(hub), quoted(name));
    format!(
        r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
# After a start with kept files, this process can have the number of the one before.
if [ -f pid ] && [ "$(cat pid)" != $$ ] && grep -q run.sh "/proc/$(cat pid)/cmdline" 2>/dev/null; then
  kill "$(cat pid)"
fi
echo $$ > pid
export HUXFLUX_SANDBOX=cloud
trap 'kill "$runner"; exit' TERM
while :; do
  ./huxflux --home "$HOME/.huxflux" --hub {hub} runner --name {name} --code-file ./code &
  runner=$!
  wait "$runner"
  sleep 5
done
"#
    )
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_not_become_a_command() {
        let text = script("https://hub.example", "it's; rm -rf ~ $(id) \"x\"");
        assert!(text.contains(r#"--name 'it'\''s; rm -rf ~ $(id) "x"' --code-file"#), "{text}");
    }

    /// Such as in a container that starts from the files of the one before, where every number is the same again.
    #[tokio::test]
    async fn it_does_not_take_itself_for_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let program = "#!/bin/sh\ntouch ran\nkill $PPID\n";
        for (name, text) in [("run.sh", script("https://hub.example", "Box")), ("huxflux", program.into())] {
            tokio::fs::write(folder.path().join(name), text).await.unwrap();
        }
        let start = "chmod +x huxflux && echo $$ > pid && exec sh run.sh";
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", start]).current_dir(folder.path()).status().await.unwrap();
        assert!(folder.path().join("ran").exists());
    }

    #[test]
    fn only_a_profile_that_allows_everything_opens_everything() {
        let host = |name: &str| name.parse::<Host>().unwrap();
        let open = |wanted| network(&wanted, &host("relay.example"), &[host("api.agent.example")]);
        assert_eq!(open(Network::Everything), Value::Null);
        assert_eq!(open(Network::Nothing), json!(["relay.example", "api.agent.example"]));
        let one = Network::Hosts(vec![host("docs.example")]);
        assert_eq!(open(one), json!(["relay.example", "api.agent.example", "docs.example"]));
    }

    #[tokio::test]
    async fn only_a_program_for_linux_is_sent() {
        let folder = tempfile::tempdir().unwrap();
        let (good, bad) = (folder.path().join("good"), folder.path().join("bad"));
        tokio::fs::write(&good, b"\x7fELF...").await.unwrap();
        tokio::fs::write(&bad, b"\xcf\xfa\xed\xfe...").await.unwrap();
        assert!(is_for_linux(&good).await && !is_for_linux(&bad).await);
        assert!(!is_for_linux(&folder.path().join("missing")).await);
    }
}
