use huxflux_kernel::{ConnectionId, Error, FileHash, OutsideRequestId, RequestId, Result};
use huxflux_store::Tx;
use serde_json::{Value, json};

use crate::{
    commands::{add_words::add_words, answer::answer},
    connections_model::{Progress, Question, State, check_key},
    connections_queries::progress,
    connections_store,
    connections_voice::Voice,
};

/// Goes on with a request in one message: answers what it asks, or says more to the agent.
pub fn reply(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    id: OutsideRequestId,
    said: &Said<'_>,
    key: &str,
) -> Result<()> {
    check_key(key)?;
    let Progress { state, questions, .. } = progress(tx.connection(), me, id)?;
    // Before the key, so that someone who was removed learns nothing by repeating.
    said.voice.guest(tx.connection(), me)?;
    let fingerprint = said.fingerprint(id)?;
    if let Some((known, _)) = connections_store::with_key(tx.connection(), me, key)? {
        let text = "Something else was sent with this key.";
        return if known == fingerprint { Ok(()) } else { Err(Error::conflict("key_reused", text)) };
    }
    if said.question.is_some() || state == State::InputRequired && said.voice.is_for_worker() {
        let question =
            said.question.map_or_else(|| questions.first(), |id| questions.iter().find(|one| one.id == id));
        let missing = || Error::not_found("question_not_found", "There is no such question any more.");
        let question = question.ok_or_else(missing)?;
        answer(tx, me, (id, question.id), Some(&said.content(question)?), said.voice)?;
    } else {
        add_words(tx, me, id, (said.text, said.voice), None)?;
    }
    connections_store::save_key(tx.connection(), me, key, &fingerprint, id)
}

#[derive(Clone, Copy, Debug)]
pub struct Said<'a> {
    pub text: &'a str,
    pub data: Option<&'a Value>,
    /// Without it, the first question that is open.
    pub question: Option<RequestId>,
    pub voice: &'a Voice,
}

impl Said<'_> {
    fn fingerprint(&self, id: OutsideRequestId) -> Result<String> {
        let all = serde_json::to_vec(&(id, self.text, self.data, self.question, self.voice))?;
        Ok(FileHash::of(&all).to_string())
    }

    /// Text is enough if the question has only one field to fill in, and that takes text.
    fn content(&self, question: &Question) -> Result<Value> {
        if let Some(data) = self.data {
            return Ok(data.clone());
        }
        let fields = question.schema.get("properties").and_then(Value::as_object);
        let mut fields = fields.into_iter().flatten();
        if let (Some((name, field)), None) = (fields.next(), fields.next())
            && field.get("type").and_then(Value::as_str) == Some("string")
        {
            return Ok(json!({ name: self.text.trim() }));
        }
        Err(Error::invalid("invalid_answer", "Answer with data that fits the schema of the question."))
    }
}
