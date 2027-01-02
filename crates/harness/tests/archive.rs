//! Reading the conversations that a harness has saved.

use std::path::Path;

use huxflux_harness::{Archive, Harness, Said, SavedConversation};
use huxflux_protocol::ItemKind;
use huxflux_testkit::fake_saved::{SAVED, saved, words};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::session::fake;

#[expect(clippy::disallowed_methods, reason = "a short test helper")]
fn with(quirks: &str, conversations: &[Value]) -> (Harness, TempDir) {
    let folder = TempDir::new().unwrap();
    let file = folder.path().join("saved.json");
    std::fs::write(&file, serde_json::to_vec(conversations).unwrap()).unwrap();
    let mut harness = fake(quirks);
    harness.environment.insert(SAVED.into(), file.to_str().unwrap().into());
    (harness, folder)
}

async fn open(harness: &Harness) -> Archive {
    Archive::open(harness, &std::env::temp_dir()).await.unwrap()
}

#[tokio::test]
async fn they_are_listed_one_page_after_another() {
    let mut odd = saved("c", "/c", " ", &[]);
    odd["updatedAt"] = json!("yesterday");
    let all = [saved("a", "/a", "Fix it", &[]), json!({ "sessionId": "x", "updates": [] }), odd];
    let (harness, _folder) = with("", &all);
    let mut archive = open(&harness).await;
    let first = archive.list(None).await.unwrap();
    let at = Some(1_777_629_600_000);
    let one = |session: &str, title: Option<&str>, changed_at_ms| SavedConversation {
        session: session.into(),
        folder: format!("/{session}").into(),
        title: title.map(Into::into),
        changed_at_ms,
    };
    assert_eq!(first.found, [one("a", Some("Fix it"), at)], "one without a folder is of no use");
    let last = archive.list(first.next.as_deref()).await.unwrap();
    assert_eq!((last.found, last.next), (vec![one("c", None, None)], None));
}

#[tokio::test]
async fn one_is_read_whole_with_or_without_opening_it() {
    let mut helper = words("agent", "h", "I am a helper");
    helper["of"] = json!("another");
    let many = (0..300).map(|number| words("agent", "2", &format!("{number} ")));
    let updates: Vec<_> = [words("user", "1", "Count"), helper].into_iter().chain(many).collect();
    for quirks in ["", "no-read,load"] {
        let (harness, _folder) = with(quirks, &[saved("a", "/a", "", &updates)]);
        let said = open(&harness).await.read("a", Path::new("/a")).await.unwrap();
        let counted: String = (0..300).map(|number| format!("{number} ")).collect::<Vec<_>>().concat();
        let entry = Said::Entry { kind: ItemKind::Text, content: json!({ "text": counted }) };
        assert_eq!(said, [Said::Message("Count".into()), entry], "{quirks}");
        let gone = open(&harness).await.read("b", Path::new("/a")).await.unwrap_err();
        assert_eq!(gone.code(), "session_lost", "{quirks}");
    }
}

#[tokio::test]
async fn it_says_why_it_cannot() {
    let refused = async |harness: &Harness| open(harness).await.list(None).await.unwrap_err();
    assert_eq!(refused(&fake("")).await.code(), "not_supported");
    assert_eq!(refused(&with("no-read", &[]).0).await.code(), "not_supported", "none could be read");
    let signed_out = refused(&with("signed-out", &[]).0).await;
    assert_eq!(signed_out.code(), "sign_in_required");
    assert!(signed_out.message().contains("fake login"), "{signed_out}");
    let (too_new, _folder) = with("too-new", &[]);
    let refused = Archive::open(&too_new, &std::env::temp_dir()).await.err().unwrap();
    assert_eq!(refused.code(), "harness_too_new");
}
