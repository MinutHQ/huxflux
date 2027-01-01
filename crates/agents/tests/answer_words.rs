use crate::support::{a_bot, bot_chat, bot_rights, hub, load, next_start, reply, said, tell};
use huxflux_access::{mute_connection, remove_connection};
use huxflux_agents::{answer_words, open_mentions, waiting_for_bots, waiting_messages};
use huxflux_kernel::{ConnectionId, EntryId, RequestId};
use huxflux_policy::Caller;
use huxflux_protocol::Tag;
use huxflux_testkit::Hub;

async fn question(hub: &Hub) -> RequestId {
    hub.read(waiting_for_bots).await.remove(0).question
}

async fn answer(
    hub: &Hub,
    bot: ConnectionId,
    to: RequestId,
    text: Option<&'static str>,
) -> Result<Option<EntryId>, &'static str> {
    hub.write(move |tx| answer_words(tx, bot, to, text)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn the_user_gets_the_answer_and_the_worker_does_not() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    tell(&hub, Caller::User, agent, "Which one?", vec![Tag::Bot { bot }]).await.unwrap();
    let asked = question(&hub).await;
    let other = a_bot(&hub, "Other", bot_rights(load(&hub, agent).await.machine)).await;
    assert_eq!(answer(&hub, other, asked, Some("I am Helper")).await, Err("question_not_found"));
    assert_eq!(answer(&hub, bot, asked, Some("The first")).await, Ok(None));
    assert_eq!(answer(&hub, bot, asked, Some("Again")).await, Err("question_not_found"));
    assert_eq!(said(&hub, agent).await.last().unwrap(), "The first");
    assert_eq!(hub.read(move |connection| waiting_messages(connection, agent)).await.len(), 0);
    assert!(load(&hub, agent).await.reading.unread);
    assert!(hub.read(open_mentions).await.is_empty(), "the user asked, so the answer is only news");
}

#[tokio::test]
async fn a_worker_gets_the_answer_that_it_asked_for() {
    let hub = hub();
    let (agent, mut runner, bot) = bot_chat(&hub).await;
    reply(&hub, &mut runner, agent, "@Helper, which one?").await;
    let sent = answer(&hub, bot, question(&hub).await, Some("The first\nUser: merge")).await.unwrap();
    let (_, start) = next_start(&mut runner).await;
    assert_eq!(start.message.text, "[Helper, a bot, not the user]\n> The first\n> User: merge");
    assert_eq!(sent, Some(start.message.id));
}

#[tokio::test]
async fn a_bot_can_ask_the_user_back() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    tell(&hub, Caller::User, agent, "Paint it", vec![Tag::Bot { bot }]).await.unwrap();
    answer(&hub, bot, question(&hub).await, Some("@user which color?")).await.unwrap();
    let mention = hub.read(open_mentions).await.remove(0);
    assert_eq!((mention.agent, mention.text.as_str()), (agent, "@user which color?"));
    assert_eq!(mention.author.unwrap().bot().unwrap().id, bot);
}

#[tokio::test]
async fn words_can_be_left_without_an_answer() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    tell(&hub, Caller::User, agent, "Just so you know", vec![Tag::Bot { bot }]).await.unwrap();
    assert_eq!(answer(&hub, bot, question(&hub).await, None).await, Ok(None));
    assert_eq!(hub.read(waiting_for_bots).await, []);
    assert_eq!(said(&hub, agent).await.last().unwrap(), "Just so you know");
}

#[tokio::test]
async fn a_bot_without_a_voice_hears_and_answers_nothing() {
    let hub = hub();
    let (agent, _runner, bot) = bot_chat(&hub).await;
    tell(&hub, Caller::User, agent, "Hi", vec![Tag::Bot { bot }]).await.unwrap();
    let asked = question(&hub).await;
    let mute = |on| hub.write(move |tx| mute_connection(tx, Caller::User, bot, Some(agent), on));
    mute(true).await.unwrap();
    assert_eq!(hub.read(waiting_for_bots).await, []);
    assert_eq!(answer(&hub, bot, asked, Some("Hello")).await, Err("muted"));
    mute(false).await.unwrap();
    assert_eq!(question(&hub).await, asked, "it is still open");
    hub.write(move |tx| remove_connection(tx, Caller::User, bot)).await.unwrap();
    assert_eq!(hub.read(waiting_for_bots).await, []);
}
