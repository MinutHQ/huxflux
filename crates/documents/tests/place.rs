//! People see where an agent works, although it has no editor.

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_documents::Document;
use loro::{LoroDoc, cursor::Cursor};

use crate::{pages::page, support::document};

/// What an app makes of the place: everything in front of the cursor.
fn before(document: &Document, ends: &[&str]) -> String {
    let doc = LoroDoc::from_snapshot(&document.everything().unwrap()).unwrap();
    let cursors: Vec<Cursor> =
        ends.iter().map(|end| Cursor::decode(&BASE64_STANDARD.decode(end).unwrap()).unwrap()).collect();
    let places: Vec<usize> =
        cursors.iter().map(|cursor| doc.get_cursor_pos(cursor).unwrap().current.pos).collect();
    let text = doc.get_container(cursors[0].container.clone()).unwrap().into_text().unwrap().to_string();
    let letters: Vec<char> = text.chars().collect();
    assert_eq!(places[0], places[1], "nothing is selected");
    letters[..places[0]].iter().collect()
}

fn step(document: &mut Document, old: &str, new: &str) -> Option<String> {
    let (version, base) = (document.version(), document.written().unwrap());
    document.merge(&base, &base.replace(old, new)).unwrap();
    document.place_since(&version).unwrap()
}

#[test]
fn in_a_document_it_is_what_was_written_last() {
    let mut document = document("# Zelt 🏕\n\nOne.\n\nTwo.\n");
    let place = step(&mut document, "Two.", "Two and three.").unwrap();
    let found = before(&document, &place.split('.').collect::<Vec<_>>());
    assert_eq!(found, "# Zelt 🏕\n\nOne.\n\nTwo and three");
    let place = step(&mut document, "One.\n\n", "").unwrap();
    let found = before(&document, &place.split('.').collect::<Vec<_>>());
    assert_eq!(found, "# Zelt 🏕\n\n", "where it was");
    assert_eq!(step(&mut document, "nothing", "to do"), None);
}

#[test]
fn in_a_page_it_is_a_block_and_the_words_in_it() {
    let mut document = page("<body>\n<h1>Trip</h1>\n<ul>\n  <li>Ada</li>\n</ul>\n</body>\n");
    let place = step(&mut document, "<li>Ada</li>", "<li>Ada</li>\n  <li>Grace H.</li>").unwrap();
    let parts = place.split('~').collect::<Vec<_>>();
    let [block, ends @ ..] = parts.as_slice() else { panic!("{place}") };
    assert!(block.contains('@'), "{place}");
    assert_eq!(before(&document, ends), "Grace H.");
    let styled = step(&mut document, "<h1>", "<h1 class=\"big\">").unwrap();
    assert!(styled.contains('@') && !styled.contains('~'), "{styled}");
    step(&mut document, "\n  <li>Ada</li>", "");
}
