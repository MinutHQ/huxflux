use std::collections::{BTreeMap, BTreeSet};

use huxflux_agents::choices;
use huxflux_kernel::{Error, MachineId, Result};
use huxflux_machines::machines;
use huxflux_pulls::CodeHosts;
use huxflux_store::Store;
use rusqlite::Connection;

use crate::{
    importer_copy::EarlierDatabase,
    importer_earlier_store as earlier,
    importer_folder::{Found, check_folder, look, usable},
    importer_http::Copies,
    importer_model::{Counts, Kind, LeftOut, NewImport, Odd, Preview, shortened},
    importer_plan::{EarlierRepository, Plan, PlannedAgent, folders, harness, plan},
    importer_running::check_stopped,
    importer_store::{Known, known},
    importer_tasks::{PlannedTask, planned_tasks},
};

/// All that an import needs, read once.
pub(crate) struct Ready {
    pub(crate) database: EarlierDatabase,
    pub(crate) earlier: Vec<EarlierRepository>,
    pub(crate) plan: Plan,
    pub(crate) tasks: Vec<PlannedTask>,
    pub(crate) found: Found,
    pub(crate) known: BTreeMap<Kind, Known>,
}

/// Refuses while the earlier version runs. Nothing is changed, here or there.
pub(crate) async fn prepare(
    store: &Store,
    hosts: &CodeHosts,
    copies: &Copies,
    new: &NewImport,
) -> Result<Ready> {
    let folder = check_folder(&new.folder)?;
    check_stopped(folder, &copies.ports).await?;
    let database = EarlierDatabase::copy(folder, &copies.folder).await?;
    let found = look(folder).await;
    let (earlier, agents, tasks) = database
        .read(|connection| {
            Ok((
                earlier::repositories(connection)?,
                earlier::agents(connection)?,
                earlier::tasks(connection)?,
            ))
        })
        .await?;
    let machine = new.machine;
    let (known, machine_harnesses, chosen) =
        store.read(move |connection| on_hub(connection, machine)).await?;
    let default = found.default_harness.as_deref().or(chosen.as_deref()).unwrap_or("claude");
    let default = harness(default, "claude").0;
    let usable = usable(folders(&earlier, &agents)).await;
    let mut plan = plan(&earlier, &agents, &usable, &default);
    let tasks = planned_tasks(&tasks, found.tickets.as_deref(), &mut plan.odd);
    plan.odd.extend(missing_harnesses(&plan.agents, &machine_harnesses));
    for agent in &plan.agents {
        if agent.pull.as_ref().is_some_and(|pull| hosts.find(pull).is_err()) {
            let problem = "Its link to a pull request isn't one of a known code host, so it is left out.";
            plan.odd.push(Odd::new(agent.name.clone(), problem));
        }
    }
    Ok(Ready { database, earlier, plan, tasks, found, known })
}

type OnHub = (BTreeMap<Kind, Known>, BTreeMap<String, bool>, Option<String>);

/// What is imported already, which harnesses the machine has, and the default one.
fn on_hub(connection: &Connection, machine: MachineId) -> Result<OnHub> {
    let kinds = [Kind::Repository, Kind::Agent, Kind::Task, Kind::Settings];
    let known = kinds.into_iter().map(|kind| Ok((kind, known(connection, kind)?))).collect::<Result<_>>()?;
    let machine = machines(connection)?.into_iter().find(|one| one.id == machine);
    let machine =
        machine.ok_or_else(|| Error::not_found("machine_not_found", "There is no such machine."))?;
    let harnesses = machine.harnesses.into_iter().map(|one| (one.name, one.installed)).collect();
    Ok((known, harnesses, choices(connection, None)?.default.map(|choice| choice.harness)))
}

/// Empty if the machine hasn't said yet which ones it has.
fn missing_harnesses(agents: &[PlannedAgent], installed: &BTreeMap<String, bool>) -> Vec<Odd> {
    let used: BTreeSet<_> = agents.iter().map(|agent| agent.harness.as_str()).collect();
    let missing =
        used.into_iter().filter(|name| !installed.is_empty() && installed.get(*name) != Some(&true));
    let problem = "Some conversations use it, but it isn't installed on this machine. Install it before you go on \
                   with them, or choose another one there.";
    missing.map(|name| Odd::new(name, problem)).collect()
}

/// What an import would do now.
pub async fn preview(store: &Store, hosts: &CodeHosts, copies: &Copies, new: &NewImport) -> Result<Preview> {
    let ready = prepare(store, hosts, copies, new).await?;
    let (sizes, left_out, mut odd) = ready
        .database
        .read(|connection| Ok((earlier::sizes(connection)?, left_out(connection)?, damage(connection)?)))
        .await?;
    let Ready { plan, tasks, found, known, .. } = ready;
    let is_new = |kind: Kind, id: &str| known.get(&kind).is_none_or(|known| !known.contains_key(id));
    let agents: Vec<_> = plan.agents.iter().filter(|agent| is_new(Kind::Agent, &agent.id)).collect();
    let new = Counts {
        repositories: plan.repositories.iter().filter(|one| is_new(Kind::Repository, &one.id)).count(),
        conversations: agents.len(),
        tasks: tasks.iter().filter(|task| is_new(Kind::Task, &task.id)).count(),
    };
    let already = |kind: Kind| known.get(&kind).map_or(0, BTreeMap::len);
    let stay = agents.iter().filter(|agent| agent.stays).count();
    odd.extend(plan.odd);
    Ok(Preview {
        new,
        already: Counts {
            repositories: already(Kind::Repository),
            conversations: already(Kind::Agent),
            tasks: already(Kind::Task),
        },
        messages: agents.iter().filter_map(|agent| sizes.get(&agent.id)).sum(),
        stay,
        move_out: agents.len() - stay,
        left_out,
        again: found.again,
        odd: shortened(odd),
    })
}

/// What the rows are called for the user, which ones, and why they stay behind.
const LEFT_OUT: &[(&str, &str, &str)] = &[
    ("Deleted conversations", "agents WHERE deleted_at IS NOT NULL", "You deleted them."),
    (
        "Unsent drafts",
        "agents WHERE trim(coalesce(draft, '')) <> '' AND deleted_at IS NULL",
        "Copy those you need.",
    ),
    ("Automations", "automations", "This hub has none yet. Their scripts stay in the earlier folder."),
    (
        "Chats about pull requests",
        "pr_chat_messages",
        "Here, workers talk about their pull requests themselves.",
    ),
    (
        "Steps of helpers inside a conversation",
        "tool_calls WHERE parent_id IS NOT NULL",
        "Their result is there.",
    ),
    ("Terminal output", "terminal_lines", "It was only for looking at."),
    (
        "Repositories with run or archive scripts, a preview address or an icon",
        "repos WHERE coalesce(run_script, archive_script, preview_url, icon, '') <> ''",
        "This hub has no place for these. Copy the scripts that you need.",
    ),
    (
        "Worktrees that were made ahead",
        "worktree_pool",
        "They are empty. The earlier version can remove them.",
    ),
    ("Yearly summaries", "wrapped_summaries", "This feature is gone."),
];

fn left_out(connection: &Connection) -> Result<Vec<LeftOut>> {
    let mut left_out = Vec::new();
    for (what, rows, why) in LEFT_OUT {
        let count = earlier::count(connection, rows)?;
        if count > 0 {
            left_out.push(LeftOut { what: (*what).into(), count, why: (*why).into() });
        }
    }
    Ok(left_out)
}

/// Rows that can't have been written like this. Each is imported as well as it can be.
const DAMAGE: &[(&str, &str)] = &[
    (
        "messages WHERE agent_id NOT IN (SELECT id FROM agents)",
        "They belong to no conversation, so they are left out.",
    ),
    (
        "messages WHERE julianday(created_at) IS NULL",
        "Their time can't be read. They stay where they were saved.",
    ),
    (
        "messages WHERE role NOT IN ('user', 'assistant')",
        "Nobody knows who wrote them. They count as the agent's.",
    ),
    ("tool_calls WHERE NOT json_valid(args)", "What the tool got can't be read. It is kept as text."),
];

fn damage(connection: &Connection) -> Result<Vec<Odd>> {
    let mut odd = Vec::new();
    for (rows, problem) in DAMAGE {
        let count = earlier::count(connection, rows)?;
        let what = if rows.starts_with("messages") { "messages" } else { "steps" };
        if count > 0 {
            odd.push(Odd::new(format!("{count} {what}"), *problem));
        }
    }
    Ok(odd)
}
