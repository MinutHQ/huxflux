//! One question to a model, away from every conversation.

use huxflux_kernel::{Error, Result, find_setting};
use huxflux_protocol::ItemKind;
use serde_json::Value;

use crate::{
    harness_definition::Harness,
    harness_opening::Start,
    harness_session::Session,
    harness_transcript::{Ended, Output},
};

const MODEL: &str = "model";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    /// Missing if the harness doesn't say.
    pub tokens: Option<u64>,
}

/// Starts a program for this question only, in an empty folder. Without a `model`, its small one is used. Never
/// falls back to another model, which could cost far more.
pub async fn ask(harness: &Harness, start: Start, model: Option<&str>, question: &str) -> Result<Answer> {
    let start = Start { for_question: true, ..start };
    let (session, mut outputs) = Session::start(harness, start).await?;
    let settings = session.settings();
    let model = match model {
        Some(model) => model,
        None => small_model(&settings, &harness.questions.small_models).ok_or_else(|| {
            let text = format!("Choose a model for this. {} lists no small one that we know.", harness.title);
            Error::conflict("no_small_model", text)
        })?,
    };
    if find_setting(&settings, MODEL)?.get("currentValue").and_then(Value::as_str) != Some(model) {
        session.set(MODEL, model.into()).await?;
    }
    session.prompt(question).await?;
    let mut answer = Answer { text: String::new(), tokens: None };
    let (mut last, mut counted) = (None, 0);
    while let Some(output) = outputs.recv().await {
        match output {
            Output::Entry { id, kind: ItemKind::Text, content } => {
                last = Some(id);
                let text = content.get("text").and_then(Value::as_str).unwrap_or_default();
                // What it said before was on the way to the answer.
                text.clone_into(&mut answer.text);
            }
            Output::Text { id, text } if last == Some(id) => answer.text.push_str(&text),
            Output::Tokens(used) => counted += used.total,
            // After one call to a model, that is the same.
            Output::Context(now) => answer.tokens = Some(now.tokens),
            // It has nothing to ask for, and nobody is there to answer.
            Output::Asked { .. } => session.stop().await?,
            Output::Ended(Ended::Finished) => {
                let tokens = if counted > 0 { Some(counted) } else { answer.tokens };
                return Ok(Answer { tokens, ..answer });
            }
            Output::Ended(Ended::Failed(error) | Ended::UsageLimit { error, .. }) => return Err(error),
            Output::Ended(Ended::Stopped) => break,
            _ => {}
        }
    }
    Err(Error::conflict("no_answer", format!("{} did not answer the question.", harness.title)))
}

/// Options can be in groups, which have `options` of their own.
fn small_model<'a>(settings: &'a Value, words: &[String]) -> Option<&'a str> {
    let options = find_setting(settings, MODEL).ok()?.get("options")?.as_array()?;
    let mut all = Vec::new();
    for option in options {
        match option.get("options").and_then(Value::as_array) {
            Some(group) => all.extend(group),
            None => all.push(option),
        }
    }
    let has = |option: &Value, word: &str| {
        ["value", "name"].iter().any(|field| {
            option.get(field).and_then(Value::as_str).is_some_and(|text| text.to_lowercase().contains(word))
        })
    };
    words.iter().find_map(|word| all.iter().find(|option| has(option, word))?.get("value")?.as_str())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_small_model_is_found_by_its_name_in_the_order_of_the_words() {
        let settings = json!([{ "id": "model", "options": [
            { "value": "big", "name": "Big" },
            { "group": "new", "options": [{ "value": "f2", "name": "Two Flash" }, { "value": "f2-lite" }] },
        ] }]);
        let words = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(small_model(&settings, &words(&["lite", "flash"])), Some("f2-lite"));
        assert_eq!(small_model(&settings, &words(&["flash"])), Some("f2"));
        assert_eq!(small_model(&settings, &words(&["mini"])), None);
        assert_eq!(small_model(&settings, &[]), None);
        assert_eq!(small_model(&Value::Null, &words(&["flash"])), None);
    }
}
