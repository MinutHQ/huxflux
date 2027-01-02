use std::time::Duration;

use huxflux_harness::{AnswerTokens, Ended, Harness, Output, Session, Start};
use huxflux_protocol::{Cost, TokenUse};
use tokio::time::timeout;

use crate::session::{Talk, fake, in_folder, start};

const ANSWER: &str = r#"answer {"stopReason":"end_turn","usage":{"totalTokens":960,"inputTokens":900,"outputTokens":60,"thoughtTokens":40}}"#;

fn call(total: u64) -> TokenUse {
    let known = |count| Some(count);
    TokenUse {
        total,
        input: known(0),
        cache_read: known(total - 10),
        cache_written: known(0),
        output: known(10),
    }
}

/// The tokens until the turn has ended.
async fn tokens(talk: &mut Talk, script: &str) -> Vec<TokenUse> {
    talk.session.prompt(script).await.unwrap();
    let mut all = Vec::new();
    loop {
        match talk.next().await {
            Output::Tokens(used) => all.push(used),
            Output::Ended(_) => return all,
            _ => {}
        }
    }
}

async fn with_answers() -> Talk {
    let harness = Harness { answer_tokens: Some(AnswerTokens::ThoughtsApart), ..fake("") };
    let (session, outputs) = Session::start(&harness, in_folder(&std::env::temp_dir())).await.unwrap();
    Talk { session, outputs }
}

#[tokio::test]
async fn each_call_to_a_model_is_reported_once_also_if_the_turn_is_stopped() {
    let mut talk = start("", in_folder(&std::env::temp_dir())).await.unwrap();
    assert_eq!(tokens(&mut talk, "tokens 100\ntokens 200\nend cancelled").await, [call(100), call(200)]);
    assert_eq!(tokens(&mut talk, "tokens 300\nfail no").await, [call(300)]);
    assert_eq!(tokens(&mut talk, ANSWER).await, [], "these may be for the whole conversation");
}

#[tokio::test]
async fn numbers_in_the_answer_count_only_for_a_harness_that_has_no_others() {
    let mut talk = with_answers().await;
    for _ in 0..2 {
        let used = tokens(&mut talk, ANSWER).await;
        assert_eq!(used.iter().map(|used| used.total).collect::<Vec<_>>(), [1000]);
    }
    assert_eq!(tokens(&mut talk, &format!("tokens 100\n{ANSWER}")).await, [call(100)], "not twice");
    assert_eq!(tokens(&mut talk, "say no numbers").await, []);
}

#[tokio::test]
async fn an_old_conversation_brings_its_limits_but_not_its_tokens() {
    let old = Start { session: Some("ses-1".into()), ..in_folder(&std::env::temp_dir()) };
    let mut talk = start("no-resume,load,knows-limits", old).await.unwrap();
    let Output::Limits(pools) = talk.next().await else { panic!("no limits") };
    assert_eq!(pools[0].meters[0].used_percent, Some(30.0));
    assert_eq!(tokens(&mut talk, "tokens 100").await, [call(100)]);
}

#[tokio::test]
async fn limits_context_and_cost_come_as_the_agent_reports_them() {
    let mut talk = start("", in_folder(&std::env::temp_dir())).await.unwrap();
    talk.session.prompt("quota 12.5\nused 500 1000 0.25\nused 600").await.unwrap();
    let Output::Limits(pools) = talk.next().await else { panic!("no limits") };
    assert_eq!((pools[0].id.as_str(), pools[0].meters[0].used_percent), ("plan", Some(12.5)));
    let cost = Cost { currency: "USD".into(), micros: 250_000 };
    for expected in [(500, Some(1000), Some(cost)), (600, None, None)] {
        let Output::Context(now) = talk.next().await else { panic!("no context") };
        assert_eq!((now.tokens, now.size, now.cost), expected);
    }
    assert!(matches!(talk.next().await, Output::Ended(Ended::Finished)));
}

#[tokio::test]
async fn a_setting_applies_after_the_tokens_sent_before_it_even_if_nobody_reads_them() {
    let mut talk = start("busy-between", in_folder(&std::env::temp_dir())).await.unwrap();
    while talk.outputs.try_recv().is_ok() {}
    let mut modes = ["edit", "ask"].into_iter().cycle();
    let mut applied = 0;
    // Without a reader the queue fills up, and then the next setting has to wait.
    while let Some(mode) = modes.next()
        && let Ok(result) = timeout(Duration::from_millis(200), talk.session.set("mode", mode.into())).await
    {
        result.unwrap();
        applied += 1;
        assert_eq!(talk.outputs.len(), applied);
    }
    assert!(applied > 0);
}
