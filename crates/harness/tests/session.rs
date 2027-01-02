use std::{collections::BTreeMap, path::Path, time::Duration};

use huxflux_harness::{Added, Ended, Harness, Output, Questions, Session, Start, ToolsAs};
use huxflux_kernel::{CommandId, Error, RequestId, Result};
use huxflux_testkit::fake_agent::{ARGUMENTS, SWITCH};
use serde_json::{Value, json};
use tokio::{sync::mpsc::Receiver, time::timeout};

const SOON: Duration = Duration::from_secs(20);

pub(crate) fn fake(quirks: &str) -> Harness {
    Harness {
        name: "fake".into(),
        title: "Fake".into(),
        program: std::env::current_exe().unwrap().to_str().unwrap().into(),
        arguments: ARGUMENTS.map(Into::into).into(),
        environment: BTreeMap::from([(SWITCH.into(), quirks.into())]),
        uses: None,
        install: None,
        sign_in: Some("fake login".into()),
        tools: ToolsAs::Mcp,
        questions: Questions { small_models: vec!["small".into()], ..Questions::default() },
        needs: Some(huxflux_harness::Needs::default()),
        shared_login: None,
        accounts: None,
        keychain: None,
        skills: None,
        answer_tokens: None,
    }
}

pub(crate) struct Talk {
    pub(crate) session: Session,
    pub(crate) outputs: Receiver<Output>,
}

pub(crate) fn in_folder(folder: &Path) -> Start {
    Start { folder: folder.into(), ..Start::default() }
}

pub(crate) async fn start(quirks: &str, start: Start) -> Result<Talk> {
    let (session, outputs) = timeout(SOON, Session::start(&fake(quirks), start)).await.unwrap()?;
    let mut talk = Talk { session, outputs };
    assert!(matches!(talk.next().await, Output::Settings(_)), "the settings come first");
    Ok(talk)
}

pub(crate) async fn talk(quirks: &str) -> Talk {
    start(quirks, in_folder(&std::env::temp_dir())).await.unwrap()
}

pub(crate) async fn refused(quirks: &str, options: Start) -> Error {
    match start(quirks, options).await {
        Ok(_) => panic!("it started"),
        Err(error) => error,
    }
}

impl Talk {
    pub(crate) async fn next(&mut self) -> Output {
        timeout(SOON, self.outputs.recv()).await.unwrap().unwrap()
    }

    /// Everything that was said until the turn ended.
    pub(crate) async fn rest(&mut self) -> (String, Ended) {
        let mut said = String::new();
        loop {
            match self.next().await {
                Output::Entry { kind: huxflux_protocol::ItemKind::Text, content, .. } => {
                    said += content["text"].as_str().unwrap();
                }
                Output::Text { text, .. } => said += &text,
                Output::Added { .. } => {}
                Output::Ended(ended) => return (said, ended),
                other => panic!("{other:?}"),
            }
        }
    }

    pub(crate) async fn finish(&mut self, message: &str) -> String {
        self.session.prompt(message).await.unwrap();
        let (said, ended) = self.rest().await;
        assert!(matches!(ended, Ended::Finished), "{ended:?}");
        said
    }

    async fn question(&mut self) -> (RequestId, Value) {
        match self.next().await {
            Output::Asked { question, content } => (question, content),
            other => panic!("{other:?}"),
        }
    }
}

fn failure(ended: Ended) -> Error {
    match ended {
        Ended::Failed(error) => error,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn turns_follow_each_other() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    let mut talk = start("", in_folder(&path)).await.unwrap();
    assert_eq!(talk.session.id(), "ses-1");
    assert_eq!(talk.finish("say Hello\nsay  you").await, "Hello you");
    assert_eq!(talk.finish("folder").await, path.to_str().unwrap());
    assert_eq!(talk.finish("subagent secret\nsay done").await, "done");
}

#[tokio::test]
async fn everything_said_comes_before_the_end() {
    let mut talk = talk("").await;
    assert_eq!(talk.finish("flood 5000").await.len(), 5000);
}

#[tokio::test]
async fn only_one_turn_runs_at_a_time() {
    let mut talk = talk("").await;
    talk.session.prompt("wait").await.unwrap();
    let error = talk.session.prompt("say no").await.unwrap_err();
    assert_eq!(error.code(), "turn_running");
    talk.session.add(CommandId::generate(), "go").await.unwrap();
    assert_eq!(talk.rest().await.0, "heard go");
}

#[tokio::test]
async fn a_message_can_join_a_running_turn() {
    let mut talk = talk("").await;
    assert_eq!(talk.session.add(CommandId::generate(), "early").await.unwrap(), Added::TooLate);
    talk.session.prompt("wait").await.unwrap();
    assert_eq!(talk.session.add(CommandId::generate(), "more").await.unwrap(), Added::ToThisTurn);
    assert_eq!(talk.rest().await.0, "heard more");
    assert_eq!(talk.session.add(CommandId::generate(), "late").await.unwrap(), Added::TooLate);
}

#[tokio::test]
async fn what_is_said_after_a_message_is_a_new_entry_after_it() {
    let mut talk = talk("").await;
    talk.session.prompt("say before\nwait").await.unwrap();
    let Output::Entry { id: before, .. } = talk.next().await else { panic!("no text") };
    let message = CommandId::generate();
    talk.session.add(message, "go").await.unwrap();
    assert!(matches!(talk.next().await, Output::Added { command } if command == message));
    assert!(matches!(talk.next().await, Output::Entry { id, .. } if id != before));
}

#[tokio::test]
async fn a_message_that_just_missed_the_turn_is_reported() {
    let mut talk = talk("").await;
    talk.session.prompt("wait-and-miss").await.unwrap();
    assert_eq!(talk.session.add(CommandId::generate(), "more").await.unwrap(), Added::TooLate);
    assert_eq!(talk.rest().await.0, "");
}

#[tokio::test]
async fn adding_a_message_fails_at_once_if_the_agent_crashes() {
    let talk = talk("").await;
    talk.session.prompt("wait-and-crash Oops").await.unwrap();
    let error = timeout(SOON, talk.session.add(CommandId::generate(), "more")).await.unwrap().unwrap_err();
    assert_eq!(error.message(), "Fake stopped working. Oops");
}

#[tokio::test]
async fn an_agent_that_takes_no_messages_says_so() {
    let talk = talk("no-steering").await;
    talk.session.prompt("wait").await.unwrap();
    assert_eq!(talk.session.add(CommandId::generate(), "more").await.unwrap_err().code(), "not_supported");
}

#[tokio::test]
async fn a_message_can_join_while_a_question_is_open() {
    let mut talk = talk("").await;
    talk.session.prompt("ask Delete?").await.unwrap();
    let (question, _) = talk.question().await;
    assert_eq!(talk.session.add(CommandId::generate(), "hurry").await.unwrap(), Added::ToThisTurn);
    talk.session.answer(question, &json!({ "choice": "no" })).await.unwrap();
    let said = talk.rest().await.0;
    assert_eq!(said, r#"heard hurryanswer {"outcome":{"optionId":"no","outcome":"selected"}}"#);
}

#[tokio::test]
async fn a_permission_is_given_once_and_only_with_a_known_choice() {
    let mut talk = talk("").await;
    talk.session.prompt("ask Delete?").await.unwrap();
    let (question, content) = talk.question().await;
    assert_eq!(content["kind"], "permission");
    assert_eq!(content["tool_call"]["title"], "Delete?");
    assert_eq!(content["choices"][0]["optionId"], "yes");
    for wrong in [json!({ "choice": "maybe" }), json!({ "content": {} }), json!(null)] {
        let error = talk.session.answer(question, &wrong).await.unwrap_err();
        assert_eq!(error.code(), "invalid_answer");
    }
    let yes = json!({ "choice": "yes" });
    talk.session.answer(question, &yes).await.unwrap();
    assert_eq!(talk.session.answer(question, &yes).await.unwrap_err().code(), "question_not_found");
    assert!(talk.rest().await.0.contains(r#""optionId":"yes""#));
}

#[tokio::test]
async fn a_form_can_be_filled_in_or_declined() {
    let mut talk = talk("").await;
    let answers = [
        (json!({ "content": { "name": "Bo" } }), r#"answer {"action":"accept","content":{"name":"Bo"}}"#),
        (json!({ "content": null }), r#"answer {"action":"decline"}"#),
    ];
    for (answer, heard) in answers {
        talk.session.prompt("form Your name?").await.unwrap();
        let (question, content) = talk.question().await;
        assert_eq!(content["message"], "Your name?");
        assert_eq!(content["schema"]["type"], "object");
        let error = talk.session.answer(question, &json!({ "choice": "yes" })).await.unwrap_err();
        assert_eq!(error.code(), "invalid_answer");
        talk.session.answer(question, &answer).await.unwrap();
        assert_eq!(talk.rest().await.0, heard);
    }
}

#[tokio::test]
async fn the_fields_of_a_form_come_in_the_order_of_the_agent() {
    let mut talk = talk("").await;
    talk.session.prompt("fill A new hike; Name; Distance; A note").await.unwrap();
    let (question, content) = talk.question().await;
    assert_eq!(content["fields"], json!(["name", "distance", "a_note"]));
    assert_eq!(content["schema"]["properties"]["a_note"]["title"], "A note");
    talk.session.answer(question, &json!({ "content": null })).await.unwrap();
    talk.rest().await;
}

#[tokio::test]
async fn a_question_can_be_withdrawn() {
    let mut talk = talk("").await;
    talk.session.prompt("withdraw Delete?\nsay ok").await.unwrap();
    let (asked, _) = talk.question().await;
    assert!(matches!(talk.next().await, Output::Withdrawn { question } if question == asked));
    assert_eq!(talk.rest().await.0, "ok");
    let error = talk.session.answer(asked, &json!({ "choice": "yes" })).await.unwrap_err();
    assert_eq!(error.code(), "question_not_found");
}

#[tokio::test]
async fn a_question_ends_with_its_turn() {
    let mut talk = talk("").await;
    talk.session.prompt("ask-and-forget Delete?").await.unwrap();
    let (question, _) = talk.question().await;
    talk.rest().await;
    let error = talk.session.answer(question, &json!({ "choice": "yes" })).await.unwrap_err();
    assert_eq!(error.code(), "question_not_found");
}

#[tokio::test]
async fn requests_we_do_not_support_are_refused() {
    assert_eq!(talk("").await.finish("unknown").await, "answer -32601");
}

#[tokio::test]
async fn stopping_ends_the_turn_and_its_questions() {
    for quirks in ["", "fails-when-stopped"] {
        let mut talk = talk(quirks).await;
        talk.session.stop().await.unwrap();
        for script in ["wait", "ask Delete?"] {
            talk.session.prompt(script).await.unwrap();
            let question = if script == "wait" { None } else { Some(talk.question().await.0) };
            talk.session.stop().await.unwrap();
            let (said, ended) = talk.rest().await;
            assert_eq!(said.contains(r#""outcome":"cancelled""#), question.is_some());
            assert!(matches!(ended, Ended::Stopped), "{ended:?}");
            if let Some(question) = question {
                let error = talk.session.answer(question, &json!({ "choice": "yes" })).await.unwrap_err();
                assert_eq!(error.code(), "question_not_found");
            }
        }
        assert_eq!(talk.finish("say still here").await, "still here");
        talk.session.prompt("fail for real").await.unwrap();
        assert_eq!(failure(talk.rest().await.1).code(), "harness_failed");
    }
}

#[tokio::test]
async fn a_usage_limit_says_when_it_resets_if_the_agent_knows() {
    let mut talk = talk("").await;
    for (script, expected) in [("limit 1970-01-01T00:00:02Z", Some(2000)), ("limit", None)] {
        talk.session.prompt(script).await.unwrap();
        let ended = talk.rest().await.1;
        let Ended::UsageLimit { error, resets_at_ms } = ended else { panic!("{ended:?}") };
        assert_eq!((error.code(), resets_at_ms), ("usage_limit", expected));
        assert_eq!(error.message(), "The usage limit of Fake is reached. It said: Quota exceeded");
    }
    assert_eq!(talk.finish("say back again").await, "back again");
}

#[tokio::test]
async fn failures_are_explained() {
    let mut talk = talk("").await;
    let cases = [
        ("fail Out of credit", "harness_failed", "Fake said: Out of credit"),
        ("end refusal", "refused", "The agent refused to continue."),
        ("end max_tokens", "limit_reached", "The agent reached its limit for one turn."),
        ("say bye\ncrash Out of memory", "harness_ended", "Fake stopped working. Out of memory"),
    ];
    for (script, code, message) in cases {
        talk.session.prompt(script).await.unwrap();
        let error = failure(talk.rest().await.1);
        assert_eq!((error.code(), error.message()), (code, message));
    }
    assert!(timeout(SOON, talk.outputs.recv()).await.unwrap().is_none());
    assert_eq!(talk.session.prompt("say hi").await.unwrap_err().code(), "harness_ended");
}

#[tokio::test]
async fn settings_are_found_by_id_or_category() {
    let folder = std::env::temp_dir();
    let mut talk = start("", in_folder(&folder)).await.unwrap();
    talk.session.apply(&BTreeMap::from([("model".into(), json!("large"))])).await.unwrap();
    assert_eq!(talk.finish("model").await, "large");
    talk.session.set("the-model", json!("small")).await.unwrap();
    talk.session.set("fast", json!(true)).await.unwrap();
    assert_eq!(talk.finish("model").await, "small");
    for (name, value, code) in [
        ("model", json!("huge"), "invalid_setting"),
        ("fast", json!("yes"), "invalid_setting"),
        ("mood", json!("good"), "unknown_setting"),
    ] {
        assert_eq!(talk.session.set(name, value).await.unwrap_err().code(), code);
    }
}

#[tokio::test]
async fn settings_that_depend_on_each_other_all_apply_or_it_fails() {
    let begin = async |quirks| start(quirks, in_folder(&std::env::temp_dir())).await.unwrap();
    let both = |mode: &str, model: &str| {
        BTreeMap::from([("mode".to_owned(), json!(mode)), ("model".to_owned(), json!(model))])
    };
    // By name, the mode goes first, and only the large model offers it.
    let mut talk = begin("").await;
    talk.session.apply(&both("auto", "large")).await.unwrap();
    assert_eq!(talk.finish("mode").await, "auto");
    let error = talk.session.apply(&both("auto", "small")).await.unwrap_err();
    assert!(["settings_conflict", "invalid_setting"].contains(&error.code()), "{error}");
    for (quirk, code) in [("stubborn", "settings_conflict"), ("no-settings", "unknown_setting")] {
        let talk = begin(quirk).await;
        assert_eq!(talk.session.apply(&both("edit", "small")).await.unwrap_err().code(), code);
        talk.session.apply(&BTreeMap::new()).await.unwrap();
    }
}

#[tokio::test]
async fn an_agent_that_cannot_start_says_why() {
    let options = || in_folder(&std::env::temp_dir());
    let error = refused("signed-out", options()).await;
    assert_eq!(error.code(), "sign_in_required");
    assert_eq!(error.message(), "Sign in to Fake on its machine first. Run `fake login` there.");
    assert_eq!(refused("too-new", options()).await.code(), "harness_too_new");
    let missing = Harness { program: "huxflux-no-such-program".into(), ..fake("") };
    let error = Session::start(&missing, options()).await.err().unwrap();
    assert_eq!(error.code(), "harness_missing");
    let error = refused("", in_folder(Path::new("/no/such/folder"))).await;
    assert_eq!(error.code(), "workspace_missing");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_the_session_ends_the_program() {
    // The first ends when asked, the others have to be killed.
    let polite = ends_when_dropped("", "wait");
    tokio::join!(polite, ends_when_dropped("stays", "wait"), ends_when_dropped("", "hang"));
}

#[cfg(target_os = "linux")]
async fn ends_when_dropped(quirks: &str, script: &str) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    let talk = start(quirks, in_folder(&path)).await.unwrap();
    talk.session.prompt(script).await.unwrap();
    assert!(is_used(&path));
    drop(talk.session);
    let limit = tokio::time::Instant::now() + SOON;
    while is_used(&path) {
        assert!(tokio::time::Instant::now() < limit, "the program still runs");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Whether a program runs in the folder.
#[cfg(target_os = "linux")]
#[expect(clippy::disallowed_methods, reason = "a short test helper")]
fn is_used(folder: &Path) -> bool {
    let programs = std::fs::read_dir("/proc").unwrap().flatten();
    programs
        .into_iter()
        .any(|program| std::fs::read_link(program.path().join("cwd")).is_ok_and(|cwd| cwd == folder))
}
