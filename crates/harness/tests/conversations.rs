use huxflux_harness::Start;

use crate::session::{in_folder, refused, start, talk};

#[tokio::test]
async fn a_conversation_can_go_on_from_an_earlier_moment() {
    let mut first = talk("forks").await;
    assert_eq!(first.session.cursor(), None);
    first.finish("say a").await;
    let cursor = first.session.cursor();
    assert_eq!(cursor.as_deref(), Some("after-1"));
    first.session.prompt("say a\nend refusal").await.unwrap();
    first.rest().await;
    assert_eq!(first.session.cursor(), None, "only the end of a turn that finished");

    let options = || Start {
        session: Some("ses-1".into()),
        fork_at: cursor.clone(),
        ..in_folder(&std::env::temp_dir())
    };
    let mut fork = start("forks", options()).await.unwrap();
    assert_eq!(fork.finish("forked").await, "after-1");
    for quirks in ["", "forks,forgets"] {
        assert_eq!(refused(quirks, options()).await.code(), "fork_failed", "{quirks}");
    }
}

#[tokio::test]
async fn a_conversation_can_be_continued() {
    let folder = std::env::temp_dir();
    let options = |id: &str| Start { session: Some(id.into()), ..in_folder(&folder) };
    // Loading sends all old messages again. They must not show up twice.
    for quirks in ["", "no-resume,load"] {
        let mut talk = start(quirks, options("ses-1")).await.unwrap();
        assert_eq!(talk.finish("say new").await, "new");
        assert_eq!(refused(quirks, options("ses-9")).await.code(), "session_lost");
    }
    assert_eq!(refused("no-resume", options("ses-1")).await.code(), "session_lost");
}
