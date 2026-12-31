//! Earlier tasks know more than ours do. What has no place here goes into the text.

use std::collections::{BTreeMap, BTreeSet};

use crate::{importer_model::Odd, importer_plan::name_of};

/// In bytes, as in the rule for tasks.
const LONGEST_TEXT: usize = 100_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EarlierTask {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) parent: Option<String>,
    pub(crate) repository: Option<String>,
    /// Columns that have no place of their own here.
    pub(crate) details: BTreeMap<&'static str, Option<String>>,
    pub(crate) depends_on: Vec<String>,
    /// The names of those who worked on it.
    pub(crate) workers: Vec<String>,
    pub(crate) notes: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) by_user: bool,
    pub(crate) author: String,
    pub(crate) text: String,
    pub(crate) at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedTask {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) repository: Option<String>,
    pub(crate) is_done: bool,
    /// Only those that come before it.
    pub(crate) depends_on: Vec<String>,
    /// Who wrote it, or nothing for the user, and what.
    pub(crate) notes: Vec<(Option<String>, String)>,
}

/// Each one comes after those that it depends on.
pub(crate) fn planned_tasks(tasks: &[EarlierTask], odd: &mut Vec<Odd>) -> Vec<PlannedTask> {
    let titles: BTreeMap<_, _> = tasks.iter().map(|task| (task.id.as_str(), task.title.as_str())).collect();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut planned = Vec::new();
    let mut left: Vec<_> = tasks.iter().filter(|task| !task.id.is_empty()).collect();
    while !left.is_empty() {
        let waits = |task: &&EarlierTask| {
            let mut others = task.depends_on.iter().map(String::as_str);
            others.any(|other| titles.contains_key(other) && !done.contains(other))
        };
        let (mut later, mut now): (Vec<&EarlierTask>, Vec<_>) = left.into_iter().partition(waits);
        if now.is_empty() {
            now = later.drain(..1).collect();
            let problem = "It waited for tasks that wait for it. That is left out.";
            odd.extend(now.iter().map(|task| Odd::new(name_of(&task.title), problem)));
        }
        for task in now {
            planned.push(planned_task(task, &titles, &done));
            done.insert(&task.id);
        }
        left = later;
    }
    planned
}

fn planned_task(task: &EarlierTask, titles: &BTreeMap<&str, &str>, done: &BTreeSet<&str>) -> PlannedTask {
    let detail = |name: &str| task.details.get(name).and_then(Option::as_deref);
    let status = detail("status").unwrap_or("backlog");
    let is_done = status == "done";
    let name = name_of(&task.title);
    let parent = task.parent.as_deref().and_then(|parent| titles.get(parent));
    let shown = |name, value: Option<&str>| value.map(|value| format!("- {name}: {value}"));
    let workers = (!task.workers.is_empty()).then(|| task.workers.join(", "));
    let lines = [
        shown("Title", Some(task.title.trim()).filter(|title| title.chars().count() > name.chars().count())),
        shown("Issue", detail("jira_key")),
        shown("Part of", parent.copied()),
        shown("Status", Some(status).filter(|status| !matches!(*status, "backlog" | "done"))),
        shown("Priority", detail("priority")),
        shown("Assigned to", detail("assignee")),
        shown("Sprint", detail("sprint_name")),
        shown("Worked on by", workers.as_deref()),
    ];
    let lines: Vec<_> = lines.into_iter().flatten().collect();
    let more =
        if lines.is_empty() { String::new() } else { format!("\n\nFrom before:\n{}", lines.join("\n")) };
    let text = format!("{}{more}", shortened(task.text.trim(), LONGEST_TEXT.saturating_sub(more.len())));
    let others = task.depends_on.iter().filter(|other| !is_done && done.contains(other.as_str()));
    let notes = task.notes.iter().filter(|note| !note.text.trim().is_empty()).map(|note| {
        let author = Some(note.author.clone()).filter(|author| !note.by_user && !author.is_empty());
        let day: String = note.at.chars().take_while(|c| !matches!(c, 'T' | ' ')).collect();
        let day = if day.is_empty() { day } else { format!("{day}: ") };
        (author, shortened(&format!("{day}{}", note.text.trim()), LONGEST_TEXT).to_owned())
    });
    PlannedTask {
        id: task.id.clone(),
        name,
        text: shortened(text.trim(), LONGEST_TEXT).to_owned(),
        repository: task.repository.clone(),
        is_done,
        depends_on: others.cloned().collect(),
        notes: notes.collect(),
    }
}

fn shortened(text: &str, most: usize) -> &str {
    text.get(..text.floor_char_boundary(most)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, depends_on: &[&str]) -> EarlierTask {
        let depends_on = depends_on.iter().map(|&other| other.to_owned()).collect();
        EarlierTask { id: id.into(), title: id.to_uppercase(), depends_on, ..EarlierTask::default() }
    }

    #[test]
    fn tasks_come_after_what_they_depend_on() {
        let mut odd = Vec::new();
        let tasks = [task("a", &["b", "gone"]), task("b", &["c"]), task("c", &[])];
        let planned = planned_tasks(&tasks, &mut odd);
        let order: Vec<_> = planned.iter().map(|one| (one.id.as_str(), one.depends_on.join(","))).collect();
        assert_eq!(order, [("c", String::new()), ("b", "c".into()), ("a", "b".into())]);
        assert_eq!(odd, []);
    }

    #[test]
    fn a_circle_is_opened_and_told() {
        let mut odd = Vec::new();
        let planned = planned_tasks(&[task("a", &["b"]), task("b", &["a"]), task("s", &["s"])], &mut odd);
        assert_eq!(planned.len(), 3);
        let dependent: Vec<_> = planned.iter().filter(|one| !one.depends_on.is_empty()).collect();
        assert_eq!((dependent.len(), dependent[0].id.as_str()), (1, "b"));
        assert_eq!(odd.iter().map(|one| one.about.as_str()).collect::<Vec<_>>(), ["A", "S"]);
    }

    #[test]
    fn what_has_no_place_goes_into_the_text() {
        let details = [("jira_key", "APP-1"), ("status", "in-review"), ("priority", "High")];
        let child = EarlierTask {
            text: "Do it.".into(),
            parent: Some("a".into()),
            details: details.map(|(name, value)| (name, Some(value.to_owned()))).into(),
            workers: vec!["Fix login".into()],
            notes: vec![
                Note { by_user: true, author: "me".into(), text: "ok".into(), at: "2025-01-02T03:04".into() },
                Note { by_user: false, author: "Bot".into(), text: "hi".into(), at: String::new() },
            ],
            ..task("b", &[])
        };
        let planned = planned_tasks(&[task("a", &[]), child], &mut Vec::new());
        let expected = "Do it.\n\nFrom before:\n- Issue: APP-1\n- Part of: A\n- Status: in-review\n\
                        - Priority: High\n- Worked on by: Fix login";
        assert_eq!(planned[1].text, expected);
        assert_eq!(planned[0].text, "");
        assert_eq!(planned[1].notes, [(None, "2025-01-02: ok".into()), (Some("Bot".into()), "hi".into())]);
    }

    #[test]
    fn a_finished_task_waits_for_nothing_and_long_texts_fit() {
        let details = BTreeMap::from([("status", Some("done".into()))]);
        let text = "å".repeat(LONGEST_TEXT);
        let done = EarlierTask { details, text, title: "x".repeat(200), ..task("b", &["a"]) };
        let planned = planned_tasks(&[task("a", &[]), done], &mut Vec::new());
        assert!(planned[1].is_done && planned[1].depends_on.is_empty());
        assert!(planned[1].text.len() <= LONGEST_TEXT && planned[1].text.contains("- Title: xxx"));
    }
}
