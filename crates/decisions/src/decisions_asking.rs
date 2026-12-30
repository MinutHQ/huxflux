use std::time::Duration;

use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Store, Tx};
use serde_json::json;
use tokio::time::timeout;

use crate::{
    decisions_decider::Deciders,
    decisions_model::{Choice, Overview, Question, Saved, UNSURE, Verdict, check_question, judge},
    decisions_store,
};

/// Someone waits for the answer, and can also decide without it.
const LONGEST: Duration = Duration::from_secs(8);
const LONGEST_TEXT: usize = 8000;

pub fn overview(connection: &rusqlite::Connection, deciders: &Deciders) -> Result<Overview> {
    let connection = decisions_store::connection(connection)?.map(Saved::shown);
    Ok(Overview { deciders: deciders.describe(), connection })
}

/// `None` if there is no decider, or if it gave no answer that can be used. Then ask the user.
pub async fn ask(store: &Store, deciders: &Deciders, mut question: Question) -> Result<Option<Verdict>> {
    check_question(&question)?;
    let Some(saved) = store.read(decisions_store::connection).await? else {
        return Ok(None);
    };
    question.text = question.text.chars().take(LONGEST_TEXT).collect();
    let asked = Question { options: with_unsure(&question.options), ..question.clone() };
    let answer = async { deciders.find(&saved.decider).map_err(|error| error.message().to_owned()) };
    let answer = async { answer.await?.decide(&saved.access, &asked).await };
    let answer = timeout(LONGEST, answer).await.unwrap_or_else(|_| Err("It took too long to answer.".into()));
    let verdict = answer.and_then(|answer| {
        judge(&question, &answer, saved.sure_enough)
            .ok_or_else(|| "Its answer doesn't fit the question.".into())
    });
    let problem = verdict.as_ref().err().cloned();
    if problem != saved.problem {
        store.write(move |tx| save_problem(tx, &saved, problem)).await?;
    }
    Ok(verdict.ok())
}

fn with_unsure(options: &[Choice]) -> Vec<Choice> {
    let description = "None of the others fits, or the text doesn't say enough to tell".to_owned();
    let unsure = Choice { name: UNSURE.into(), description: Some(description) };
    options.iter().cloned().chain([unsure]).collect()
}

/// Unless the user has connected another one meanwhile.
fn save_problem(tx: &mut Tx<'_>, asked: &Saved, problem: Option<String>) -> Result<()> {
    if decisions_store::connection(tx.connection())?.as_ref() != Some(asked) {
        return Ok(());
    }
    let saved = Saved { problem, ..asked.clone() };
    decisions_store::save(tx.connection(), &saved)?;
    publish(tx, None, Some(saved))
}

pub(crate) fn publish(tx: &mut Tx<'_>, by: Option<Caller>, saved: Option<Saved>) -> Result<()> {
    let data = json!({ "connection": saved.map(Saved::shown) });
    tx.publish(NewEvent {
        topic: "decider".into(),
        kind: "decider.changed",
        actor: by.map(Caller::name),
        data,
    })
}
