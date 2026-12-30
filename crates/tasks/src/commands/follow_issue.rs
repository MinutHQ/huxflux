use huxflux_kernel::{Result, TaskId};
use huxflux_store::Tx;

use crate::{
    tasks_choice::RepositoryChoice,
    tasks_flow::{HUB, change, find, publish, stepped},
    tasks_issue::{Progress, TaskIssue},
    tasks_model::{Fields, TaskRecord, check_content},
    tasks_state::{Stage, Step},
    tasks_store,
};

/// What the issue tracker says about the task.
#[derive(Clone, Debug, Default)]
pub struct IssueNews {
    pub issue: TaskIssue,
    /// The title and the text, if they are decided there.
    pub content: Option<(String, String)>,
    /// Where someone moved the issue. Never takes a task from its worker.
    pub moved_to: Option<Progress>,
}

/// For the hub itself.
pub fn follow_issue(tx: &mut Tx<'_>, id: TaskId, news: IssueNews) -> Result<()> {
    let before = find(tx.connection(), id)?;
    let task = TaskRecord { issue: Some(news.issue), ..before.clone() };
    let mut fields = match news.moved_to.and_then(|to| step(task.fields.stage, to)) {
        Some(step @ Step::Reopen) => Fields { worker: None, ..stepped(&task, step)? },
        Some(step) => stepped(&task, step)?,
        None => task.fields.clone(),
    };
    if let Some((title, text)) = news.content {
        let is_new = (&title, &text) != (&fields.title, &fields.text);
        fields = check_content(Fields { title, text, ..fields })?;
        let is_guess = fields.choice.as_ref().is_some_and(RepositoryChoice::is_from_text);
        if is_new && is_guess && fields.stage == Stage::Open {
            fields = Fields { repository: None, choice: Some(RepositoryChoice::Waiting), ..fields };
        }
    }
    let has_new_fields = fields != task.fields;
    if task.issue != before.issue {
        tasks_store::save_issue(tx.connection(), &task)?;
        if !has_new_fields {
            publish(tx, &task, "task.changed", None, &["issue".into()])?;
        }
    }
    change(tx, HUB, &task, fields).map(drop)
}

const fn step(stage: Stage, to: Progress) -> Option<Step> {
    match (to, stage) {
        (Progress::Done, Stage::Open) => Some(Step::Finish),
        (Progress::Closed, Stage::Open) => Some(Step::Close),
        (Progress::Open | Progress::Started, Stage::Done | Stage::Closed) => Some(Step::Reopen),
        // Nothing to do, or someone works on it.
        _ => None,
    }
}
