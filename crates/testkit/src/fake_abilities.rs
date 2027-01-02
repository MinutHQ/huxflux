use crate::{fake_agent::Agent, fake_saved};
use jiff::{Span, Timestamp, Unit};
use serde_json::{Map, Value, json};

/// What the fake agent says that it can do.
pub(crate) fn described(has: impl Fn(&str) -> bool) -> Value {
    let mut sessions = Map::new();
    for (ability, missing) in [("resume", "no-resume"), ("additionalDirectories", "one-folder")] {
        if !has(missing) {
            sessions.insert(ability.into(), json!({}));
        }
    }
    if has("forks") {
        sessions.insert("fork".into(), json!({}));
    }
    if fake_saved::any() {
        sessions.insert("list".into(), json!({}));
    }
    json!({
        "protocolVersion": if has("too-new") { 2 } else { 1 },
        "agentCapabilities": {
            "loadSession": has("load"),
            "sessionCapabilities": sessions,
            "promptCapabilities": { "image": !has("blind") },
            "mcpCapabilities": { "http": !has("no-mcp") },
        },
        "_meta": {
            "steering": { "supported": !has("no-steering") },
            "sessionRead": { "supported": fake_saved::any() && !has("no-read") },
        },
    })
}

/// What can be set, and what applies now.
pub(crate) fn settings(model: &str, mode: &str, fast: bool) -> Value {
    let models = json!([{ "value": "small", "name": "Small" }, { "value": "large", "name": "Large" }]);
    let mut ways = vec![json!({ "value": "ask", "name": "Ask" }), json!({ "value": "edit", "name": "Edit" })];
    if model == "large" {
        ways.push(json!({ "value": "auto", "name": "Auto" }));
    }
    json!([
        { "id": "how", "category": "mode", "name": "Mode", "type": "select",
          "currentValue": mode, "options": ways },
        { "id": "the-model", "category": "model", "name": "Model", "type": "select",
          "currentValue": model, "options": models },
        { "id": "fast", "name": "Fast", "type": "boolean", "currentValue": fast },
    ])
}

/// A time, or one from now on, such as `in 3h`. To the nearest minute.
fn moment(text: &str) -> String {
    let Some(span) = text.strip_prefix("in ") else { return text.into() };
    let at = Timestamp::now() + span.parse::<Span>().unwrap();
    at.round(Unit::Minute).unwrap().to_string()
}

/// The user's plan is used up, until this time if there is one.
pub(crate) fn limit(id: &Value, resets_at: &str) {
    let resets_at = Some(moment(resets_at)).filter(|at| !at.is_empty());
    let data = json!({ "errorKind": "rate_limit", "resetsAt": resets_at });
    Agent::send(&json!({ "jsonrpc": "2.0", "id": id,
        "error": { "code": -32003, "message": "Quota exceeded", "data": data } }));
}

/// A moment that a conversation can go on from.
pub(crate) fn cursor(id: &str) -> Value {
    json!({ "sessionUpdate": "cursor_update", "capabilities": { "fork": {} }, "cursorId": id })
}

pub(crate) fn permission(title: &str) -> Value {
    let options = json!([
        { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
        { "optionId": "no", "name": "Reject", "kind": "reject_once" },
    ]);
    let call = json!({ "toolCallId": "call-1", "title": title });
    json!({ "sessionId": "ses-1", "toolCall": call, "options": options })
}

pub(crate) fn form(message: &str) -> Value {
    let schema = json!({ "type": "object", "properties": { "name": { "type": "string" } } });
    json!({ "sessionId": "ses-1", "mode": "form", "message": message, "requestedSchema": schema })
}

/// A question and its choices, with `; ` between them.
pub(crate) fn choice(rest: &str) -> Value {
    let (message, choices) = rest.split_once("; ").unwrap();
    let choices: Vec<_> = choices.split("; ").collect();
    let choice = json!({ "type": "string", "title": "Your choice", "enum": choices });
    let schema = json!({ "type": "object", "properties": { "choice": choice }, "required": ["choice"] });
    json!({ "sessionId": "ses-1", "mode": "form", "message": message, "requestedSchema": schema })
}

/// Several things to fill in, with `; ` between them. As text, because `Value` would sort them.
pub(crate) fn fields(rest: &str) -> String {
    let mut parts = rest.split("; ");
    let message = json!(parts.next().unwrap());
    let field = |title: &str| {
        let name = title.to_lowercase().replace(' ', "_");
        format!("{}:{}", json!(name), json!({ "type": "string", "title": title }))
    };
    let fields: Vec<_> = parts.map(field).collect();
    let schema = format!(r#"{{"type":"object","properties":{{{}}}}}"#, fields.join(","));
    format!(r#"{{"sessionId":"ses-1","mode":"form","message":{message},"requestedSchema":{schema}}}"#)
}

pub(crate) fn words(text: &str) -> Value {
    json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } })
}

/// Steps that only report something. Returns false for any other.
pub(crate) fn report(step: &str, rest: &str) -> bool {
    let update = match step {
        "say" => words(rest),
        "update" => serde_json::from_str(rest).unwrap(),
        "used" => context(rest),
        "commands" => commands(rest),
        // A message that only starts like a command, but was marked as text.
        "read" => words(&format!("read {rest}")),
        "compact" | "/compact" if !rest.is_empty() => {
            compact(rest);
            return true;
        }
        _ if step.starts_with('/') => words(format!("ran {step} {rest}").trim_end()),
        "tokens" => tokens(rest),
        "quota" => {
            quota(rest);
            return true;
        }
        _ => return false,
    };
    Agent::update("ses-1", &update);
    true
}

pub(crate) fn report_if(has_quirk: bool, step: &str, rest: &str) {
    if has_quirk {
        report(step, rest);
    }
}

/// How it ends, and how long the conversation is then. Such as `completed 9000 200000`, or `failed No model`.
fn compact(rest: &str) {
    let (status, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let id = format!("compaction-{:?}", std::time::Instant::now());
    let update = |status: &str, error: Option<&str>| {
        let update = json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": status,
            "error": error });
        Agent::update("ses-1", &update);
    };
    update("in_progress", None);
    if status == "completed" {
        update(status, None);
        Agent::update("ses-1", &context(rest));
    } else {
        update(status, Some(rest).filter(|error| !error.is_empty()));
    }
}

/// How long the conversation is, how long it can be, and what it has cost in dollars. The last two are optional.
pub(crate) fn context(numbers: &str) -> Value {
    let mut numbers = numbers.split(' ').map(|number| serde_json::from_str::<Value>(number).unwrap());
    let (used, size) = (numbers.next(), numbers.next());
    let cost = numbers.next().map(|amount| json!({ "amount": amount, "currency": "USD" }));
    json!({ "sessionUpdate": "usage_update", "used": used, "size": size, "cost": cost })
}

/// One call to a model. Of its tokens, 10 are new output and the rest came from the cache, or as many as a second number
/// says.
pub(crate) fn tokens(rest: &str) -> Value {
    let (total, new) = rest.split_once(' ').unwrap_or((rest, "10"));
    let (total, new): (u64, u64) = (total.parse().unwrap(), new.parse().unwrap());
    let usage = json!({ "totalTokens": total, "inputTokens": total - new, "outputTokens": new,
        "cachedReadTokens": total - new, "cachedWriteTokens": 0 });
    json!({ "sessionUpdate": "token_usage", "usage": usage })
}

/// How much of five hours and of the week the user has used, in percent, and when both start again.
/// Such as `30 55 2h 90h`. Only the first is needed.
pub(crate) fn quota(rest: &str) {
    let mut words = rest.split(' ');
    let now = words.next().unwrap();
    let week = words.next().unwrap_or(now);
    let mut meter = |id: &str, label: &str, window: &str, hours: i64, used: &str| {
        let used: f64 = used.parse().unwrap();
        let status = if used >= 100.0 { "exceeded" } else { "ok" };
        // The same until it has reset, or each report would be news.
        let length = hours * 3600;
        let next = (Timestamp::now().as_second() / length + 1) * length;
        let resets_at = words.next().map_or_else(
            || Timestamp::from_second(next).unwrap().to_string(),
            |span| moment(&format!("in {span}")),
        );
        json!({ "meterId": id, "label": label, "window": window, "usedPercent": used, "status": status,
            "resetsAt": resets_at })
    };
    let meters = [
        meter("five_hour", "5 hour limit", "PT5H", 5, now),
        meter("seven_day", "Weekly limit", "P7D", 7 * 24, week),
    ];
    let params = json!({ "pools": [{ "poolId": "plan", "meters": meters }] });
    Agent::send(&json!({ "jsonrpc": "2.0", "method": "quota/status_update", "params": params }));
}

/// Just after a conversation was opened, as real agents do.
pub(crate) fn list_commands(has: impl Fn(&str) -> bool) {
    if has("commands") {
        report("commands", "review compact logout");
    }
    if has("fewer-commands") {
        report("commands", "compact");
    }
}

/// The names of all commands, with spaces between them.
fn commands(names: &str) -> Value {
    let command = |name| json!({ "name": name, "description": format!("Does {name} (project)"), "input": { "hint": "[what]" } });
    let commands: Vec<_> = names.split_whitespace().map(command).collect();
    json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands })
}
