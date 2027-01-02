//! What becomes of each repository and conversation. The preview and the import use the same plan.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::importer_model::Odd;

const LONGEST_NAME: usize = 100;
/// Those that both versions know, by their names here.
const HARNESSES: &[&str] = &["claude", "codex", "gemini", "antigravity", "pi"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EarlierRepository {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) folder: String,
    /// Has the worktrees of its conversations.
    pub(crate) worktrees: String,
    pub(crate) base: Option<String>,
    pub(crate) remote: Option<String>,
    pub(crate) prefix: Option<String>,
    pub(crate) setup: Option<String>,
    /// Without version control.
    pub(crate) is_plain: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EarlierAgent {
    pub(crate) id: String,
    pub(crate) repository: Option<String>,
    pub(crate) title: String,
    pub(crate) is_finished: bool,
    pub(crate) line: Option<String>,
    pub(crate) base: Option<String>,
    /// The name of its worktree.
    pub(crate) place: String,
    /// It worked in the folder of the repository itself.
    pub(crate) in_repository: bool,
    pub(crate) provider: String,
    pub(crate) session: Option<String>,
    pub(crate) pull: Option<String>,
    pub(crate) started_by: Option<String>,
    /// The conversation whose worktree it used.
    pub(crate) shares_with: Option<String>,
    pub(crate) created_at_ms: Option<i64>,
    pub(crate) updated_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedRepository {
    pub(crate) id: String,
    pub(crate) name: String,
    /// Missing if it isn't there anymore.
    pub(crate) folder: Option<String>,
    pub(crate) setup: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedAgent {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) harness: String,
    pub(crate) repository: Option<String>,
    pub(crate) folder: Option<String>,
    /// Goes on in this folder. Only one conversation can.
    pub(crate) stays: bool,
    pub(crate) line: Option<String>,
    pub(crate) base: Option<String>,
    pub(crate) started_by: Option<String>,
    pub(crate) session: Option<String>,
    pub(crate) pull: Option<String>,
    pub(crate) began_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) repositories: Vec<PlannedRepository>,
    pub(crate) agents: Vec<PlannedAgent>,
    pub(crate) odd: Vec<Odd>,
}

impl EarlierRepository {
    fn folder_of(&self, agent: &EarlierAgent) -> Option<String> {
        if agent.in_repository || self.is_plain {
            return Some(self.folder.clone()).filter(|folder| !folder.is_empty());
        }
        if agent.place.is_empty() || self.worktrees.is_empty() {
            return None;
        }
        Some(format!("{}/{}", self.worktrees.trim_end_matches('/'), agent.place))
    }

    fn without_remote(&self, base: Option<&String>) -> Option<String> {
        let base = base.filter(|_| !self.is_plain)?;
        let remote = format!("{}/", self.remote.as_deref().unwrap_or("origin"));
        Some(base.strip_prefix(&remote).unwrap_or(base).to_owned())
    }
}

/// Every folder that matters, and whether it needs version control to be of use.
pub(crate) fn folders(repositories: &[EarlierRepository], agents: &[EarlierAgent]) -> BTreeMap<String, bool> {
    let known: HashMap<_, _> = repositories.iter().map(|one| (one.id.as_str(), one)).collect();
    let worktrees = agents.iter().filter_map(|agent| {
        let repository = known.get(agent.repository.as_deref()?)?;
        Some((repository.folder_of(agent)?, !repository.is_plain))
    });
    repositories.iter().map(|one| (one.folder.clone(), !one.is_plain)).chain(worktrees).collect()
}

/// `usable` are the folders that are still there. `default` is the harness for those that nobody knows.
pub(crate) fn plan(
    repositories: &[EarlierRepository],
    agents: &[EarlierAgent],
    usable: &BTreeSet<String>,
    default: &str,
) -> Plan {
    let mut odd = Vec::new();
    let known: HashMap<_, _> = repositories.iter().map(|one| (one.id.as_str(), one)).collect();
    let owners = owners(&known, agents, usable);
    let ids: BTreeSet<_> = agents.iter().map(|agent| agent.id.as_str()).collect();
    let planned = in_order(agents).into_iter().filter_map(|agent| {
        let name = name_of(&agent.title);
        if agent.id.is_empty() {
            odd.push(Odd::new(name, "It has no ID, so it can't be imported."));
            return None;
        }
        let mut say = |problem: String| odd.push(Odd::new(name.clone(), problem));
        let repository = agent.repository.as_deref().and_then(|id| known.get(id).copied());
        if agent.repository.is_some() && repository.is_none() {
            say("Its repository is gone. It gets an empty folder with its first message.".into());
        }
        let folder = repository.and_then(|repository| repository.folder_of(agent));
        let stays = folder.as_ref().is_some_and(|folder| owners.get(folder) == Some(&agent.id.as_str()));
        let (harness, is_known) = harness(&agent.provider, default);
        if !is_known {
            say(format!(
                "It used \"{}\", which this hub doesn't know. It goes on with {harness}.",
                agent.provider
            ));
        }
        let was_there = |id: &&String| **id != agent.id && ids.contains(id.as_str());
        Some(PlannedAgent {
            id: agent.id.clone(),
            harness,
            repository: repository.map(|repository| repository.id.clone()),
            folder,
            stays,
            line: agent.line.clone().filter(|_| repository.is_some_and(|repository| !repository.is_plain)),
            base: repository.and_then(|one| one.without_remote(agent.base.as_ref().or(one.base.as_ref()))),
            started_by: agent.started_by.as_ref().filter(was_there).cloned(),
            session: agent.session.clone().filter(|_| is_known),
            pull: agent.pull.clone(),
            began_ms: agent.created_at_ms.or(agent.updated_at_ms).unwrap_or(0),
            name,
        })
    });
    let agents = planned.collect();
    let repositories = repositories.iter().filter(|one| !one.id.is_empty());
    let repositories = repositories.map(|one| planned_repository(one, usable, &mut odd)).collect();
    Plan { repositories, agents, odd }
}

fn planned_repository(
    one: &EarlierRepository,
    usable: &BTreeSet<String>,
    odd: &mut Vec<Odd>,
) -> PlannedRepository {
    let name = name_of(&one.name);
    let folder = usable.contains(&one.folder).then(|| one.folder.clone());
    if folder.is_none() {
        let problem =
            format!("Its folder {} isn't there. Set it before you go on with its work.", one.folder);
        odd.push(Odd::new(name.clone(), problem));
    }
    if one.setup.as_ref().is_some_and(|script| script.contains("HUXFLUX_")) {
        let problem = "Its setup script uses variables of the earlier version, such as HUXFLUX_REPO. This hub \
                       doesn't set them, so change the script.";
        odd.push(Odd::new(name.clone(), problem));
    }
    PlannedRepository { id: one.id.clone(), name, folder, setup: one.setup.clone() }
}

/// The conversation that goes on in each folder that is still there. A folder has one worker here.
fn owners<'a>(
    repositories: &HashMap<&str, &EarlierRepository>,
    agents: &'a [EarlierAgent],
    usable: &BTreeSet<String>,
) -> HashMap<String, &'a str> {
    let mut owners: HashMap<String, &EarlierAgent> = HashMap::new();
    let rank = |agent: &EarlierAgent| {
        (!agent.is_finished, agent.shares_with.is_none(), agent.updated_at_ms, agent.id.clone())
    };
    for agent in agents {
        let repository = agent.repository.as_deref().and_then(|id| repositories.get(id));
        let Some(folder) = repository.and_then(|repository| repository.folder_of(agent)) else { continue };
        // The user's own folder isn't taken by something that ended.
        let is_own = repository.is_some_and(|repository| repository.folder == folder);
        if !usable.contains(&folder) || is_own && agent.is_finished {
            continue;
        }
        let owner = owners.entry(folder).or_insert(agent);
        if rank(agent) > rank(owner) {
            *owner = agent;
        }
    }
    owners.into_iter().map(|(folder, agent)| (folder, agent.id.as_str())).collect()
}

/// Whoever started another one comes before it.
fn in_order(agents: &[EarlierAgent]) -> Vec<&EarlierAgent> {
    let ids: BTreeSet<_> = agents.iter().map(|agent| agent.id.as_str()).collect();
    let (mut done, mut order) = (BTreeSet::new(), Vec::new());
    let mut left: Vec<_> = agents.iter().collect();
    while !left.is_empty() {
        let waits = |agent: &&EarlierAgent| {
            agent.started_by.as_deref().is_some_and(|by| ids.contains(by) && !done.contains(by))
        };
        let (later, now): (Vec<_>, Vec<_>) = left.into_iter().partition(waits);
        // Some that wait for each other come in any order.
        let (later, now) = if now.is_empty() { (now, later) } else { (later, now) };
        done.extend(now.iter().map(|agent| agent.id.as_str()));
        order.extend(now);
        left = later;
    }
    order
}

/// And whether this hub knows what was used.
pub(crate) fn harness(provider: &str, default: &str) -> (String, bool) {
    let provider = if provider == "agent-sdk" { "claude" } else { provider };
    if HARNESSES.contains(&provider) { (provider.into(), true) } else { (default.into(), false) }
}

pub(crate) fn name_of(title: &str) -> String {
    let title: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name: String = title.trim().chars().take(LONGEST_NAME).collect();
    if name.is_empty() { "Without a name".into() } else { name.trim_end().into() }
}

/// What all branches began with, if that is the same in all repositories.
pub(crate) fn line_prefix(repositories: &[EarlierRepository]) -> Option<String> {
    let mut prefixes = repositories.iter().filter(|one| !one.is_plain).map(|one| one.prefix.as_deref());
    let first = prefixes.next()??;
    prefixes.all(|prefix| prefix == Some(first)).then(|| first.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> EarlierRepository {
        EarlierRepository {
            id: "r".into(),
            name: "App".into(),
            folder: "/app".into(),
            worktrees: "/trees/".into(),
            base: Some("origin/main".into()),
            ..EarlierRepository::default()
        }
    }

    fn agent(id: &str, place: &str) -> EarlierAgent {
        EarlierAgent {
            id: id.into(),
            title: id.into(),
            repository: Some("r".into()),
            place: place.into(),
            provider: "claude".into(),
            line: Some(format!("me/{place}")),
            session: Some("s".into()),
            ..EarlierAgent::default()
        }
    }

    fn planned(agents: &[EarlierAgent], usable: &[&str]) -> Plan {
        plan(&[app()], agents, &usable.iter().map(|&one| one.to_owned()).collect(), "codex")
    }

    fn staying(agents: &[EarlierAgent], usable: &[&str]) -> Vec<String> {
        planned(agents, usable).agents.into_iter().filter(|one| one.stays).map(|one| one.id).collect()
    }

    #[test]
    fn a_conversation_stays_in_a_worktree_that_is_there() {
        let plan = planned(&[agent("a", "a"), agent("b", "b")], &["/app", "/trees/a"]);
        assert_eq!(plan.agents[0].folder.as_deref(), Some("/trees/a"));
        assert_eq!(plan.agents.iter().map(|one| one.stays).collect::<Vec<_>>(), [true, false]);
        let sessions: Vec<_> = plan.agents.iter().map(|one| one.session.as_deref()).collect();
        assert_eq!(sessions, [Some("s"); 2], "also of one that moves, because the harness still lists it");
        assert_eq!(plan.agents[1].line.as_deref(), Some("me/b"));
        assert_eq!(plan.agents[1].base.as_deref(), Some("main"));
        assert_eq!(plan.odd, []);
    }

    #[test]
    fn a_shared_folder_goes_to_the_newest_that_is_not_finished() {
        let at = |id: &str, updated: i64| EarlierAgent { updated_at_ms: Some(updated), ..agent(id, "t") };
        let finished = EarlierAgent { is_finished: true, ..at("finished", 9) };
        let thread = EarlierAgent { shares_with: Some("old".into()), ..at("thread", 8) };
        let all = [at("old", 1), finished.clone(), thread, at("new", 2)];
        assert_eq!(staying(&all, &["/trees/t"]), ["new"]);
        assert_eq!(staying(&[finished], &["/trees/t"]), ["finished"], "its worktree has its work");
    }

    #[test]
    fn a_finished_conversation_does_not_take_the_users_own_folder() {
        let direct = |is_finished| EarlierAgent { in_repository: true, is_finished, ..agent("a", "") };
        assert_eq!(staying(&[direct(false)], &["/app"]), ["a"]);
        assert_eq!(staying(&[direct(true)], &["/app"]), [""; 0]);
    }

    #[test]
    fn whoever_started_another_comes_first_and_circles_end() {
        let by = |id: &str, by: &str| EarlierAgent { started_by: Some(by.into()), ..agent(id, id) };
        let all = [by("c", "b"), by("b", "a"), agent("a", "a"), by("x", "gone"), by("y", "z"), by("z", "y")];
        let plan = planned(&all, &[]);
        let order: Vec<_> = plan.agents.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(order, ["a", "x", "b", "c", "y", "z"]);
        let started: Vec<_> = plan.agents.iter().map(|one| one.started_by.as_deref()).collect();
        assert_eq!(started, [None, None, Some("a"), Some("b"), Some("z"), Some("y")]);
    }

    #[test]
    fn what_is_missing_or_unknown_is_told() {
        let lost = EarlierAgent { repository: Some("gone".into()), ..agent("a", "a") };
        let strange = EarlierAgent { provider: "opencode".into(), ..agent("b", "b") };
        let nameless = EarlierAgent { title: " \n".into(), ..agent("", "c") };
        let plan = planned(&[lost, strange, nameless], &["/trees/b"]);
        assert_eq!((plan.agents.len(), plan.agents[0].repository.as_deref()), (2, None));
        assert_eq!((plan.agents[1].harness.as_str(), plan.agents[1].session.as_deref()), ("codex", None));
        let about: Vec<_> = plan.odd.iter().map(|one| one.about.as_str()).collect();
        assert_eq!(about, ["a", "b", "Without a name", "App"]);
        assert_eq!(plan.repositories[0].folder, None);
    }

    #[test]
    fn plain_folders_have_no_lines() {
        let folder = EarlierRepository { is_plain: true, ..app() };
        let plan = plan(&[folder], &[agent("a", "a")], &BTreeSet::from(["/app".into()]), "claude");
        let one = &plan.agents[0];
        assert_eq!((one.folder.as_deref(), one.stays), (Some("/app"), true));
        assert_eq!((one.line.as_ref(), one.base.as_ref()), (None, None));
    }

    #[test]
    fn names_fit_the_rules_of_the_hub() {
        assert_eq!(name_of(" Fix\nlogin "), "Fix login");
        assert_eq!(name_of("\u{0}"), "Without a name");
        assert_eq!(name_of(&"å".repeat(150)).chars().count(), 100);
    }

    #[test]
    fn a_prefix_counts_only_if_all_repositories_have_it() {
        let with = |prefix: Option<&str>| EarlierRepository { prefix: prefix.map(Into::into), ..app() };
        assert_eq!(line_prefix(&[with(Some("me")), with(Some("me"))]).as_deref(), Some("me"));
        assert_eq!(line_prefix(&[with(Some("me")), with(None)]), None);
        assert_eq!(line_prefix(&[]), None);
    }
}
