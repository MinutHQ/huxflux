use huxflux_access::rights;
use huxflux_agents::{
    Work, WorkState, is_talk_held, open_questions, tokens_of_connection, waiting_for_bots, waits_for_secret,
    words_for_bot, work_for,
};
use huxflux_kernel::{ConnectionId, ErrorKind, OutsideRequestId, Result, TaskId, TurnId};
use huxflux_policy::waiting_requests;
use huxflux_projects::{ProjectState, project};
use huxflux_tasks::{Attention, TaskState, Unblocker, task};
use rusqlite::Connection;

use crate::{
    connections_model::{Kind, Progress, Question, Request, State, Told, request_not_found},
    connections_store::{self, Page},
};

/// One of this connection's own. One of another seems not to exist.
pub(crate) fn find(connection: &Connection, me: ConnectionId, id: OutsideRequestId) -> Result<Request> {
    connections_store::find(connection, me, id)?.ok_or_else(request_not_found)
}

pub fn progress(connection: &Connection, me: ConnectionId, id: OutsideRequestId) -> Result<Progress> {
    now(connection, find(connection, me, id)?)
}

pub(crate) fn listed(connection: &Connection, me: ConnectionId, page: &Page) -> Result<Vec<Progress>> {
    let requests = connections_store::page(connection, me, page)?.into_iter();
    requests.map(|request| now(connection, request)).collect()
}

/// Where the work stands, before anything about questions.
struct Stand {
    state: State,
    waits_for: Option<String>,
    needs_user: bool,
    result: Option<String>,
}

impl Stand {
    fn new(state: State) -> Self {
        Self { state, waits_for: None, needs_user: false, result: None }
    }

    fn waits(text: impl Into<String>) -> Self {
        Self { waits_for: Some(text.into()), ..Self::new(State::Working) }
    }

    fn needs_user(text: impl Into<String>) -> Self {
        Self { needs_user: true, ..Self::waits(text) }
    }
}

/// Worked out from what happened, so it can't differ from what the user sees. The end is final.
pub(crate) fn now(connection: &Connection, request: Request) -> Result<Progress> {
    let work = request.message.map(|message| work_for(connection, message)).transpose()?;
    let stand = match (&work, request.task, request.project) {
        (Some(work), ..) => of_turn(work),
        (None, Some(id), _) => of_task(connection, &request, id)?,
        (None, None, Some(id)) => {
            let project = project(connection, id)?;
            match project.state {
                ProjectState::Closed => Stand::new(State::Cancelled),
                _ if project.reached_at_ms.is_some() => {
                    Stand { result: said_last(connection, &request)?, ..Stand::new(State::Completed) }
                }
                ProjectState::Paused => Stand::needs_user("The user has paused this project."),
                _ if project.needs_attention.is_some() => {
                    Stand::needs_user("The user has to look at this project first.")
                }
                _ => Stand::new(State::Working),
            }
        }
        // Only about words, which end it with their answer.
        (None, None, None) => Stand::new(State::Completed),
    };
    let words = words_in(connection, &request)?;
    if request.state.has_ended() || stand.state.has_ended() && words.is_none() {
        let state = if request.state.has_ended() { request.state } else { stand.state };
        let told = Told::default();
        return Ok(Progress { request, state, told, questions: Vec::new(), result: stand.result });
    }
    with_questions(connection, request, stand, work.and_then(|work| work.turn), words.unwrap_or_default())
}

/// What was written to the outside agent in this chat. Its newest open request there has it, and waits for the answer.
/// `None` if there is nothing, and empty if the user has to let it through first.
fn words_in(connection: &Connection, request: &Request) -> Result<Option<Vec<Question>>> {
    let waiting = waiting_for_bots(connection)?.into_iter();
    let here: Vec<_> =
        waiting.filter(|one| one.agent == request.agent && one.bot == request.connection).collect();
    if here.is_empty() && !is_talk_held(connection, request.agent)? {
        return Ok(None);
    }
    let newest = connections_store::newest_open(connection, request.connection, request.agent)?;
    if newest != Some(request.id) {
        return Ok(None);
    }
    let words = here.iter().map(|one| {
        let text = words_for_bot(connection, one.entry)?;
        Ok(Question::of_words(one.question, &text, one.by_worker))
    });
    words.collect::<Result<_>>().map(Some)
}

fn of_turn(work: &Work) -> Stand {
    let state = match work.state {
        WorkState::Waiting => return Stand::waits("It waits for its turn."),
        WorkState::Working => State::Working,
        WorkState::AtLimit => return Stand::waits("The coding agent has reached a usage limit."),
        WorkState::Finished => State::Completed,
        WorkState::Failed => State::Failed,
        WorkState::Stopped => State::Cancelled,
    };
    let failure = || work.failure.as_ref().map(|failure| failure.message.clone());
    let result = if state == State::Failed { failure() } else { work.reply.clone() };
    Stand { result: result.filter(|_| state.has_ended()), ..Stand::new(state) }
}

fn of_task(connection: &Connection, request: &Request, id: TaskId) -> Result<Stand> {
    let task = task(connection, id)?.task;
    let blocked = task.blocked.as_ref();
    Ok(match (task.state, task.needs_attention) {
        (TaskState::Done, _) => {
            Stand { result: said_last(connection, request)?, ..Stand::new(State::Completed) }
        }
        (TaskState::Closed, _) => Stand::new(State::Cancelled),
        (_, Some(Attention::Review)) => Stand::needs_user("The user has to review the work."),
        (_, Some(Attention::WorkerStopped)) => {
            Stand::needs_user("The agent has stopped, and the user has to look at it.")
        }
        (_, Some(Attention::WorkerGone)) => Stand::needs_user("The user has to choose another agent."),
        (TaskState::Blocked, _) => match blocked {
            Some(blocked) if blocked.waits_for == Unblocker::User => {
                Stand::needs_user(format!("The user has to help: {}", blocked.reason))
            }
            Some(blocked) => Stand::waits(blocked.reason.clone()),
            None => Stand::waits("It is blocked."),
        },
        _ => Stand::new(State::Working),
    })
}

/// The last words of the agent, whichever turn they belong to.
fn said_last(connection: &Connection, request: &Request) -> Result<Option<String>> {
    Ok(huxflux_agents::turn_result(connection, request.agent)?.and_then(|result| result.reply))
}

fn with_questions(
    connection: &Connection,
    request: Request,
    stand: Stand,
    turn: Option<TurnId>,
    mut questions: Vec<Question>,
) -> Result<Progress> {
    // Without rights, nobody may answer any more.
    let rights = match rights(connection, request.connection) {
        Err(error) if error.kind() == ErrorKind::Denied => None,
        rights => Some(rights?),
    };
    let may_allow = rights.as_ref().is_some_and(|rights| rights.answers_permissions);
    let mut is_for_user = false;
    // The turn that asks can be about an earlier request to the same agent.
    let is_own = |open: &huxflux_agents::Question| match request.message {
        Some(_) => turn == Some(open.turn),
        None => request.kind != Kind::Message,
    };
    for open in open_questions(connection, request.agent)?.iter().filter(|open| is_own(open)) {
        match Question::read(open.id, &open.content, may_allow) {
            Some(question) => questions.push(question),
            None => is_for_user = true,
        }
    }
    let (mut waits_for, mut needs_user) = (stand.waits_for, stand.needs_user);
    let permission = waiting_requests(connection)?.into_iter().find(|one| {
        one.agent == request.agent || request.project.is_some() && one.project == request.project
    });
    if let Some(permission) = permission {
        (waits_for, needs_user) = (Some(format!("The user has to allow this: {}", permission.summary)), true);
    } else if waits_for_secret(connection, request.agent)? {
        (waits_for, needs_user) = (Some("The user has to give the agent something secret.".into()), true);
    } else if is_talk_held(connection, request.agent)? {
        let text = "You and the agent wrote a lot. The user has to let you go on.";
        (waits_for, needs_user) = (Some(text.into()), true);
    } else if is_for_user {
        (waits_for, needs_user) = (Some("The user has to allow what the agent wants to do.".into()), true);
    } else if let Some(rights) = rights
        && tokens_of_connection(connection, request.connection)?.new >= rights.tokens
        && waits_for.is_some()
    {
        (waits_for, needs_user) = (Some("The tokens are used up. The user can give more.".into()), true);
    }
    let state = if questions.is_empty() { State::Working } else { State::InputRequired };
    let told = Told { waits_for, needs_user, questions: questions.iter().map(|one| one.id).collect() };
    Ok(Progress { request, state, told, questions, result: None })
}
