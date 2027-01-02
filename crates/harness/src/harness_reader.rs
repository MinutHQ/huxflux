//! Reads everything a running agent sends.

use std::sync::{Arc, Mutex};

use huxflux_kernel::{CommandId, Error, RequestId};
use huxflux_protocol::TokenUse;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{
    acp_connection::{Answer, Connection, Incoming, WeakConnection, lock},
    acp_messages::{FORM, UNKNOWN_METHOD, USAGE_LIMIT},
    harness_commands::commands,
    harness_question::OpenQuestion,
    harness_session::Shared,
    harness_transcript::{Ended, Output, Transcript},
    harness_usage::{AnswerTokens, QUOTA, limits, tokens_in_answer, tokens_of_another},
};

pub(crate) struct Reader {
    pub(crate) session: String,
    pub(crate) connection: WeakConnection,
    pub(crate) shared: Arc<Mutex<Shared>>,
    pub(crate) transcript: Transcript,
    pub(crate) answer_tokens: Option<AnswerTokens>,
    /// The agent has reported tokens for this message.
    pub(crate) has_counted: bool,
    pub(crate) outputs: mpsc::Sender<Output>,
}

impl Reader {
    pub(crate) async fn run(mut self, mut incoming: mpsc::Receiver<Incoming>) {
        while let Some(message) = incoming.recv().await {
            // Without it, the session was dropped.
            let Some(connection) = self.connection.upgrade() else { return };
            let output = match message {
                Incoming::Notice { method, params } => self.notice(&method, params),
                Incoming::Request { id, method, params, fields } => {
                    self.request(&connection, id, (&method, &fields), params).await
                }
                Incoming::MessageAnswered(message, answer) => {
                    if !self.message_answered(message.command, &answer).await {
                        return;
                    }
                    // The caller may have given up.
                    drop(message.caller.send(answer));
                    None
                }
                Incoming::Answered(caller, answer) => {
                    drop(caller.send(answer));
                    None
                }
                Incoming::TurnEnded(answer) => {
                    if let Some(used) = self.tokens_in(&answer)
                        && self.outputs.send(Output::Tokens(used)).await.is_err()
                    {
                        return;
                    }
                    Some(self.turn_ended(match answer {
                        Ok(result) => how_it_ended(&result),
                        Err(problem) if problem.code == USAGE_LIMIT => Ended::UsageLimit {
                            error: connection.explain(&problem),
                            resets_at_ms: problem.resets_at_ms(),
                        },
                        Err(problem) => Ended::Failed(connection.explain(&problem)),
                    }))
                }
            };
            drop(connection);
            self.has_counted |= matches!(output, Some(Output::Tokens(_)));
            for output in output.into_iter().chain(self.transcript.also()) {
                if self.outputs.send(output).await.is_err() {
                    return;
                }
            }
        }
        let in_turn = lock(&self.shared).in_turn;
        if in_turn && let Some(connection) = self.connection.upgrade() {
            let output = self.turn_ended(Ended::Failed(connection.ended()));
            drop(self.outputs.send(output).await);
        }
    }

    /// Never counts twice, also if a newer version of the harness reports each call.
    fn tokens_in(&mut self, answer: &Answer) -> Option<TokenUse> {
        let has_counted = std::mem::take(&mut self.has_counted);
        tokens_in_answer(answer.as_ref().ok()?, self.answer_tokens.filter(|_| !has_counted)?)
    }

    /// False if nobody reads the outputs any more.
    async fn message_answered(&mut self, command: CommandId, answer: &Answer) -> bool {
        if !answer.as_ref().is_ok_and(was_added) {
            return true;
        }
        self.transcript.message_added();
        self.outputs.send(Output::Added { command }).await.is_ok()
    }

    fn turn_ended(&mut self, ended: Ended) -> Output {
        let cursor = self.transcript.turn_ended();
        let mut shared = lock(&self.shared);
        shared.cursor = cursor.filter(|_| matches!(ended, Ended::Finished));
        shared.in_turn = false;
        shared.questions.clear();
        // Some agents report an error when they are stopped.
        let ended = if shared.stopping && matches!(ended, Ended::Failed(_) | Ended::UsageLimit { .. }) {
            Ended::Stopped
        } else {
            ended
        };
        Output::Ended(ended)
    }

    fn notice(&mut self, method: &str, mut params: Value) -> Option<Output> {
        match method {
            // Other sessions belong to agents that this agent started itself.
            "session/update" if params.get("sessionId").and_then(Value::as_str) == Some(&self.session) => {
                if let Some(commands) = commands(params.get("update")?) {
                    lock(&self.shared).commands.send_replace(Some(commands));
                    return Some(Output::Commands);
                }
                self.transcript.is_compacting = Some(lock(&self.shared).is_compacting);
                let output = self.transcript.read(params.get_mut("update")?.take());
                if let Some(Output::Settings(settings)) = &output {
                    lock(&self.shared).settings = settings.clone();
                }
                output
            }
            "session/update" => tokens_of_another(params.get("update")?),
            QUOTA => limits(&params).map(Output::Limits),
            "$/cancel_request" => {
                let request = params.get("requestId")?;
                let mut shared = lock(&self.shared);
                let question = *shared.questions.iter().find(|(_, open)| open.request == *request)?.0;
                shared.questions.remove(&question);
                Some(Output::Withdrawn { question })
            }
            _ => None,
        }
    }

    async fn request(
        &self,
        connection: &Connection,
        id: Value,
        (method, fields): (&str, &[String]),
        mut params: Value,
    ) -> Option<Output> {
        let is_form = params.get("mode").and_then(Value::as_str) == Some("form");
        let mut take = |field: &str| params.get_mut(field).map(Value::take).unwrap_or_default();
        let (content, choices) = match method {
            "session/request_permission" => {
                let options = take("options");
                let ids = options.as_array().into_iter().flatten();
                let ids = ids.filter_map(|option| option.get("optionId")?.as_str().map(ToOwned::to_owned));
                let choices = Some(ids.collect());
                (json!({ "kind": "permission", "tool_call": take("toolCall"), "choices": options }), choices)
            }
            FORM if is_form => {
                let form = json!({
                    "kind": "form",
                    "message": take("message"),
                    "schema": take("requestedSchema"),
                    "fields": fields,
                });
                (form, None)
            }
            _ => {
                // If this fails, the program has ended, and that is reported separately.
                drop(connection.refuse(&id, UNKNOWN_METHOD, "Not supported by Huxflux.").await);
                return None;
            }
        };
        let open = OpenQuestion { request: id, choices };
        let question = RequestId::generate();
        let too_late = {
            let mut shared = lock(&self.shared);
            if shared.stopping || !shared.in_turn {
                Some(open)
            } else {
                shared.questions.insert(question, open);
                None
            }
        };
        if let Some(open) = too_late {
            drop(connection.answer(&open.request, open.cancelled()).await);
            return None;
        }
        Some(Output::Asked { question, content })
    }
}

pub(crate) fn was_added(answer: &Value) -> bool {
    answer.get("outcome").and_then(Value::as_str) == Some("injected")
}

fn how_it_ended(result: &Value) -> Ended {
    match result.get("stopReason").and_then(Value::as_str) {
        Some("cancelled") => Ended::Stopped,
        Some("refusal") => Ended::Failed(Error::conflict("refused", "The agent refused to continue.")),
        Some("max_tokens" | "max_turn_requests") => {
            Ended::Failed(Error::conflict("limit_reached", "The agent reached its limit for one turn."))
        }
        _ => Ended::Finished,
    }
}
