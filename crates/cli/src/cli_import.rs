use std::{env::home_dir, path::PathBuf, time::Duration};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json::json;
use tokio::time::sleep;

use crate::{cli_api::HubApi, cli_service::earlier_service, cli_settings::Settings};

/// The hub reads all of the earlier data for a preview.
const TO_READ: Duration = Duration::from_mins(10);
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// Without `--yes`, it only shows what would happen
#[derive(Debug, clap::Args)]
pub(crate) struct ImportArguments {
    /// Where the earlier version keeps its data [default: ~/huxflux]
    #[arg(long, env = "HUXFLUX_DIR")]
    from: Option<PathBuf>,
    /// The name of this computer in the hub, if the hub knows several
    #[arg(long)]
    pub(crate) machine: Option<String>,
    /// Import what is shown
    #[arg(long)]
    pub(crate) yes: bool,
}

impl ImportArguments {
    pub(crate) fn folder(&self) -> anyhow::Result<PathBuf> {
        match &self.from {
            Some(from) => Ok(std::path::absolute(from)?),
            None => Ok(home_dir().context("there is no home folder, so --from is needed")?.join("huxflux")),
        }
    }
}

#[derive(Deserialize)]
struct Machine {
    id: String,
    name: String,
}

#[derive(Default, Deserialize)]
struct Counts {
    repositories: u64,
    conversations: u64,
    tasks: u64,
}

#[derive(Deserialize)]
struct Preview {
    new: Counts,
    already: Counts,
    messages: u64,
    stay: u64,
    move_out: u64,
    left_out: Vec<LeftOut>,
    again: Vec<String>,
    odd: Vec<Odd>,
}

#[derive(Deserialize)]
struct LeftOut {
    what: String,
    count: u64,
    why: String,
}

#[derive(Deserialize)]
struct Odd {
    about: String,
    problem: String,
}

#[derive(Deserialize)]
struct Import {
    state: String,
    done: u64,
    total: u64,
    problem: Option<String>,
    odd: Vec<Odd>,
    imported: Counts,
}

/// Shows what would happen, and does it if the user said yes.
#[expect(clippy::print_stdout, reason = "for the user")]
pub(crate) async fn import(settings: &Settings, arguments: &ImportArguments) -> anyhow::Result<()> {
    let hub = HubApi::on_this_computer(settings).await?;
    let machine = this_machine(hub.snapshot("v1/machines").await?, arguments.machine.as_deref())?;
    let folder = arguments.folder()?;
    let folder = folder.to_str().context("the folder has a strange name")?;
    let new = [("folder", folder), ("machine", &machine)];
    let preview: Preview = hub.get("v1/import/preview", &new, TO_READ).await?;
    println!("{}", described(&preview));
    if let Some(file) = earlier_service() {
        let file = file.display();
        println!(
            "\nThe earlier version starts with this computer ({file}). Turn that off with its own command, \
             `huxflux service disable`, or both versions will work in the same folders."
        );
    }
    if !arguments.yes {
        println!("\nNothing has changed yet. Run this again with --yes to import.");
        return Ok(());
    }
    hub.send("v1/import", &json!({ "folder": folder, "machine": machine })).await?;
    let mut shown = None;
    loop {
        let now: Option<Import> = hub.snapshot("v1/import").await?;
        let now = now.context("the hub lost the import")?;
        if now.state != "running" {
            return ended(&now);
        }
        let percent = (now.done * 100).checked_div(now.total);
        if percent != shown {
            println!("{}%", percent.unwrap_or_default());
            shown = percent;
        }
        sleep(LOOK_EVERY).await;
    }
}

#[expect(clippy::print_stdout, reason = "for the user")]
fn ended(import: &Import) -> anyhow::Result<()> {
    for odd in &import.odd {
        println!("- {}: {}", odd.about, odd.problem);
    }
    if import.state != "done" {
        bail!("{} What was imported stays.", import.problem.as_deref().unwrap_or("The import failed."));
    }
    println!("Imported so far: {}. Don't start the earlier version again.", listed(&import.imported));
    Ok(())
}

fn this_machine(machines: Vec<Machine>, name: Option<&str>) -> anyhow::Result<String> {
    let names = machines.iter().map(|machine| machine.name.as_str()).collect::<Vec<_>>().join(", ");
    let mut fitting = machines.into_iter().filter(|machine| name.is_none_or(|name| machine.name == name));
    match (fitting.next(), fitting.next()) {
        (Some(only), None) => Ok(only.id),
        (None, _) if names.is_empty() => bail!("The hub has no machine yet. Start `huxflux` first."),
        (None, _) => bail!("The hub has no such machine. It knows these: {names}."),
        _ => bail!("Say which of these is this computer, with --machine: {names}."),
    }
}

fn listed(counts: &Counts) -> String {
    let Counts { repositories, conversations, tasks } = counts;
    format!("{repositories} repositories, {conversations} conversations and {tasks} tasks")
}

fn described(preview: &Preview) -> String {
    let mut lines = vec![format!("To import: {}, with {} messages.", listed(&preview.new), preview.messages)];
    if preview.new.conversations > 0 {
        lines.push(format!(
            "{} conversations go on in their folder. {} get a new one with your first message.",
            preview.stay, preview.move_out
        ));
    }
    if preview.already.repositories + preview.already.conversations + preview.already.tasks > 0 {
        lines.push(format!("Imported before, and left as it is now: {}.", listed(&preview.already)));
    }
    let left_out = preview.left_out.iter().map(|one| format!("{} ({}): {}", one.what, one.count, one.why));
    let odd = preview.odd.iter().map(|one| format!("{}: {}", one.about, one.problem));
    let parts: [(&str, Vec<String>); 3] = [
        ("Left out", left_out.collect()),
        ("To do again here", preview.again.clone()),
        ("Looks odd", odd.collect()),
    ];
    for (title, items) in parts {
        if !items.is_empty() {
            lines.push(format!("\n{title}:"));
            lines.extend(items.iter().map(|item| format!("- {item}")));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_is_clear_or_the_user_is_asked() {
        let machines = |names: &[&str]| {
            let machine = |name: &&str| Machine { id: format!("id of {name}"), name: (*name).into() };
            names.iter().map(machine).collect::<Vec<_>>()
        };
        let id =
            |names: &[&str], name| this_machine(machines(names), name).map_err(|error| error.to_string());
        assert_eq!(id(&["a"], None).unwrap(), "id of a");
        assert_eq!(id(&["a", "b"], Some("b")).unwrap(), "id of b");
        assert!(id(&["a", "b"], None).unwrap_err().contains("--machine: a, b"));
        assert!(id(&["a"], Some("x")).unwrap_err().contains("no such machine"));
        assert!(id(&[], None).unwrap_err().contains("Start `huxflux` first"));
    }
}
