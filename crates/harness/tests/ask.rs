use huxflux_harness::{Answer, Harness, Output, Questions, Start, ask};
use serde_json::json;

use crate::session::{fake, in_folder, start, talk};

async fn answer(harness: &Harness, model: Option<&str>, question: &str) -> huxflux_kernel::Result<Answer> {
    let start = Start { folder: std::env::temp_dir(), ..Start::default() };
    ask(harness, start, model, question).await
}

#[tokio::test]
async fn a_question_gets_one_answer_from_the_chosen_model() {
    let harness = fake("");
    let text = |answer: Answer| answer.text;
    assert_eq!(answer(&harness, None, "model").await.map(text).unwrap(), "small");
    assert_eq!(answer(&harness, Some("large"), "model").await.map(text).unwrap(), "large");
    let long = "update {\"sessionUpdate\": \"agent_thought_chunk\", \"content\": {\"type\": \"text\", \"text\": \"hm\"}}\nsay a\nsay b";
    assert_eq!(answer(&harness, None, long).await.unwrap(), Answer { text: "ab".into(), tokens: None });
    let used = answer(&harness, None, "Name this work: call it Fix login").await.unwrap();
    assert_eq!(used, Answer { text: "Fix login".into(), tokens: Some(700) });
}

#[tokio::test]
async fn it_never_uses_another_model_or_asks_the_user() {
    let harness = fake("");
    let without = Harness { questions: Questions::default(), ..harness.clone() };
    assert_eq!(answer(&without, None, "model").await.unwrap_err().code(), "no_small_model");
    assert_eq!(answer(&harness, Some("huge"), "model").await.unwrap_err().code(), "invalid_setting");
    assert_eq!(
        answer(&fake("no-settings"), Some("small"), "model").await.unwrap_err().code(),
        "unknown_setting"
    );
    assert_eq!(answer(&harness, None, "ask Delete it?").await.unwrap_err().code(), "no_answer");
    assert_eq!(answer(&harness, None, "say x\nfail broken").await.unwrap_err().code(), "harness_failed");
}

#[tokio::test]
async fn only_questions_get_the_session_for_questions() {
    let session = json!({ "tools": [] }).as_object().unwrap().clone();
    let mut harness = fake("");
    harness.questions.session = session;
    assert_eq!(answer(&harness, None, "meta").await.unwrap().text, "{\"tools\":[]}");
    let folder = std::env::temp_dir();
    assert_eq!(start("", in_folder(&folder)).await.unwrap().finish("meta").await, "null");
}

#[tokio::test]
async fn a_title_is_passed_on_and_other_news_about_the_session_is_not() {
    let mut talk = talk("").await;
    let update = "update {\"sessionUpdate\": \"session_info_update\", ";
    let script =
        format!("{update}\"title\": \"Fix login\"}}\n{update}\"title\": null}}\n{update}\"_meta\": {{}}}}");
    talk.session.prompt(script.as_str()).await.unwrap();
    let mut titles = Vec::new();
    while let Some(output) = talk.outputs.recv().await {
        match output {
            Output::Title(title) => titles.push(title),
            Output::Ended(_) => break,
            _ => {}
        }
    }
    assert_eq!(titles, ["Fix login"]);
}
