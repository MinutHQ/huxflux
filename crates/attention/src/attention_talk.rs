//! What bots and workers need in a chat that they share with the user.

use huxflux_agents::{held_talks, open_mentions};
use huxflux_kernel::Result;
use huxflux_protocol::{Author, BotAuthor};
use rusqlite::Connection;
use serde_json::json;

use crate::{
    attention_answers::{Answer, Takes},
    attention_model::{Kind, Need},
};

pub(crate) fn mentions(connection: &Connection) -> Result<Vec<Need>> {
    let need = |mention: huxflux_agents::Mention| {
        let at = format!("/v1/agents/{}/messages", mention.agent);
        let dismiss_at = format!("/v1/mentions/{}/dismiss", mention.entry);
        let bot = mention.author.as_ref().and_then(Author::bot);
        let to = bot.filter(|_| mention.can_answer).map(|bot| json!([{ "kind": "bot", "bot": bot.id }]));
        let body = to.map_or_else(|| json!({}), |tags| json!({ "tags": tags }));
        let answer = Answer::post("Answer", &at, body).needs("/text", "Message", Takes::Text {});
        let text = match &mention.author {
            Some(author) => format!("{}: {}", who(author), mention.text),
            None => mention.text,
        };
        Need {
            agent: Some(mention.agent),
            answers: vec![answer, Answer::post("Leave it", &dismiss_at, json!({}))],
            answer_at: Some(at),
            dismiss_at: Some(dismiss_at),
            ..Need::new(Kind::Mention, format!("mention:{}", mention.entry), "", text)
        }
    };
    Ok(open_mentions(connection)?.into_iter().map(need).collect())
}

pub(crate) fn talks(connection: &Connection) -> Result<Vec<Need>> {
    let need = |talk: huxflux_agents::HeldTalk| {
        let at = format!("/v1/agents/{}/talk", talk.agent);
        let text =
            format!("{} and the worker wrote ten messages without you. Can they go on?", a_bot(&talk.bot));
        Need {
            agent: Some(talk.agent),
            answers: vec![
                Answer::post("Go on", &at, json!({ "go_on": true })),
                Answer::post("Stop", &at, json!({ "go_on": false })),
            ],
            answer_at: Some(at),
            ..Need::new(Kind::Talk, format!("talk:{}", talk.entry), "", text)
        }
    };
    Ok(held_talks(connection)?.into_iter().map(need).collect())
}

fn who(author: &Author) -> String {
    match author {
        Author::Guest { name, through, .. } => format!("{name}, through {}", a_bot(through)),
        Author::Bot(bot) => a_bot(bot),
        Author::User {} | Author::Worker { .. } | Author::Huxflux {} => "The worker".into(),
    }
}

/// Always with the word, because its name and system can be anything.
fn a_bot(bot: &BotAuthor) -> String {
    match &bot.system {
        Some(system) => format!("{} (bot, {system})", bot.name),
        None => format!("{} (bot)", bot.name),
    }
}
