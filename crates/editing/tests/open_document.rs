use huxflux_artifacts::Visitor;
use huxflux_editing::{Opening, Person};

use crate::support::{Desk, PLAN};

#[tokio::test]
async fn it_begins_with_the_file_letter_for_letter() {
    let odd = "\u{feff}# Hi  \r\n* a\n+ b\n\n\n<b onclick=x>\n\\* &amp; 🥾";
    for source in [PLAN, odd, ""] {
        let desk = Desk::with(&[("plan.md", source.as_bytes())]).await;
        let window = desk.joins("Laptop").await;
        assert_eq!(window.shows(), source);
        assert_eq!((window.opened.kind.as_str(), window.opened.version), ("markdown", 1));
    }
}

#[tokio::test]
async fn it_survives_a_restart_of_the_hub() {
    let mut desk = Desk::new().await;
    let mut window = desk.joins("Laptop").await;
    window.types(6, " B");
    window.sends(&desk).await.unwrap();
    window.types(0, "#");
    desk.restarts();
    assert_eq!(window.sends(&desk).await, Err("not_open"));
    assert!(window.comes_back(&desk).await, "the same document");
    window.sends(&desk).await.unwrap();
    let other = desk.joins("Phone").await;
    assert_eq!(other.shows(), window.shows());
    assert!(other.shows().starts_with("## Plan B\n"));
}

#[tokio::test]
async fn only_text_that_can_be_edited_opens() {
    for (files, code) in [
        (vec![("a.html", b"<p>".as_slice())], "not_editable"),
        (vec![("a.md", b"\xff\xfe".as_slice())], "not_text"),
        (vec![("a.md", b"a\0".as_slice())], "not_text"),
        (vec![("a.md", [b'a'; 2 * 1024 * 1024 + 1].as_slice())], "too_large_to_edit"),
    ] {
        let desk = Desk::with(&files).await;
        assert_eq!(desk.tries("Laptop", Visitor::USER).await.err(), Some(code));
    }
    let mut desk = Desk::new().await;
    desk.plan = huxflux_kernel::ArtifactId::generate();
    let person = Person { visitor: Visitor::USER, holder: "a".into(), device: "a".into() };
    let opened = desk.editing.open(person, desk.plan, Opening::default()).await;
    assert_eq!(opened.err().map(|error| error.code()), Some("artifact_not_found"));
}
