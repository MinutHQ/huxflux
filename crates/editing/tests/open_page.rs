//! A page is edited in the same way as a document. Only what is in the document is different.

use huxflux_artifacts::Visitor;
use huxflux_editing::News;
use loro::{LoroText, TreeID, TreeParentId};

use crate::support::{Desk, Window};

const PAGE: &str = "<!DOCTYPE html>\n<body CLASS=a>\n<h1>Trip</h1>\n<section>\n  <p>On Monday.\n</section>\n<script>go()</script>\n</body>\n";

/// The parts directly in the page.
fn parts(window: &Window) -> Vec<TreeID> {
    window.doc.get_tree("page").children(TreeParentId::Root).unwrap()
}

fn words(window: &Window, part: TreeID) -> LoroText {
    let about = window.doc.get_tree("page").get_meta(part).unwrap();
    about.get("t").unwrap().into_container().unwrap().into_text().unwrap()
}

#[tokio::test]
async fn people_and_an_agent_change_a_page_and_the_rest_stays_as_it_was() {
    let mut desk = Desk::with(&[("index.html", PAGE.as_bytes()), ("a.png", b"a")]).await;
    let (mut one, mut other) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    assert_eq!(one.opened.kind, "html");
    words(&one, parts(&one)[0]).insert(4, " north").unwrap();
    one.doc.commit();
    one.sends(&desk).await.unwrap();
    let section = parts(&other)[1];
    other.doc.get_tree("page").mov_to(section, TreeParentId::Root, 0).unwrap();
    other.doc.commit();
    let new = PAGE.replace("Monday", "Friday");
    desk.agent_sends(1, &[("index.html", new.as_bytes()), ("a.png", b"b")]).await.unwrap();
    other.sends(&desk).await.unwrap();
    for window in [&mut one, &mut other] {
        window.hears_all().await;
        assert_eq!(words(window, parts(window)[1]).to_string(), "Trip north");
    }
    desk.restarts();
    assert!(one.comes_back(&desk).await);
    desk.later(60).await;
    let title = "\n<h1>Trip</h1>";
    let expected = new.replace(title, "").replace("</section>", "</section>\n<h1>Trip north</h1>");
    assert_eq!(desk.text(desk.versions().await).await, expected);
}

#[tokio::test]
async fn whoever_sends_something_that_is_no_page_changes_nothing() {
    let desk = Desk::with(&[("index.html", PAGE.as_bytes())]).await;
    let (mut one, mut other) = (desk.joins("Laptop").await, desk.joins("Phone").await);
    let title = parts(&one)[0];
    let about = one.doc.get_tree("page").get_meta(title).unwrap();
    about.insert("a:onclick", "alert(1)").unwrap();
    one.doc.commit();
    assert_eq!(one.sends(&desk).await, Err("broken_change"));
    assert!(!other.hears_all().await.iter().any(|news| matches!(news, News::Changed { .. })));
}

#[tokio::test]
async fn a_page_with_too_many_parts_is_not_opened() {
    let many = "<p>a</p>".repeat(20_001);
    let desk = Desk::with(&[("index.html", many.as_bytes())]).await;
    assert_eq!(desk.tries("Laptop", Visitor::USER).await.err(), Some("too_large_to_edit"));
}
