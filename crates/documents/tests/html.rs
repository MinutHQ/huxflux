use std::time::Instant;

use huxflux_documents::{Document, Kind, LARGEST};
use loro::{TreeParentId, UndoManager};

use crate::{pages::page, support::Editor};

const PAGE: &str = "<!DOCTYPE html>\r\n<html lang=en>\n<head><title>Trip</title>\n<style>p{color:red}</style></head>\n\
<body CLASS='a'>\n  <!-- Top -->\n  <h1 id=top>Spring &amp; <em>summer</EM></h1>\n  <section style=\"padding: 1em\">\n\
    <p>One\n    <p class=x>Two <a href='/b?c&d'>link</a><br/>more\n    <img src=a.png alt=\"\">\n  </section>\n\
  <ul><li>Tent<li>Map</ul>\n  <script>if (1 < 2) alert('</p>')</script>\n  loose <b>words</b>\n</body>\n</html>\n";

fn after(change: impl Fn(&Editor)) -> String {
    let mut hub = page(PAGE);
    let mut editor = Editor::open(&hub, 1);
    change(&editor);
    editor.sends(&mut hub).unwrap();
    hub.written().unwrap()
}

#[test]
fn everything_that_nobody_touched_stays() {
    assert_eq!(after(|editor| editor.writes("Two", "!")), PAGE.replace("Two", "Two!"));
    assert_eq!(after(|editor| editor.writes("more", " <i>x</i>")), PAGE.replace("more", "more <i>x</i>"));
    let styled = after(|editor| editor.sets(editor.part("<section"), "s:color", Some("#123")));
    assert_eq!(styled, PAGE.replace("padding: 1em", "padding: 1em; color: #123"));
    let named = after(|editor| editor.sets(editor.part("<h1"), "a:title", Some("A \"map\"")));
    assert_eq!(named, PAGE.replace("id=top", "id=top title=\"A &quot;map&quot;\""));
    let moved = after(|editor| editor.moves_after(editor.part("<h1"), editor.part("<section")));
    let title = "\n  <!-- Top -->\n  <h1 id=top>Spring &amp; <em>summer</EM></h1>";
    assert_eq!(moved, PAGE.replace(title, "").replace("</section>", &format!("</section>{title}")));
    let gone = after(|editor| editor.removes(editor.part("loose")));
    assert_eq!(gone, PAGE.replace("\n  loose <b>words</b>", ""));
}

#[test]
fn a_page_stays_letter_for_letter() {
    let pieces = [
        "<p>",
        "</p>",
        "<b>",
        "</b>",
        "<div a='>'>",
        "</div>",
        "x",
        " ",
        "\n",
        "<!--",
        "-->",
        "<li>",
        "<ul>",
        "</ul>",
        "<table>",
        "<tr>",
        "<td>",
        "</table>",
        "<svg>",
        "</svg>",
        "<script>",
        "</script>",
        "<br>",
        "<img/>",
        "<",
        "</",
        "'",
        "\"",
        "<body>",
        "</body>",
        "<a href=x>",
        "</a>",
        "ü",
        "<select>",
        "<svg/>",
        "<plaintext>",
        "<head>",
        "</html>",
    ];
    let mut random = fastrand::Rng::with_seed(3);
    for _ in 0..3_000 {
        let source: String = (0..random.usize(..16)).map(|_| pieces[random.usize(..pieces.len())]).collect();
        let made =
            Document::new(Kind::Html, &source, 1).unwrap_or_else(|error| panic!("{source:?}: {error}"));
        assert_eq!(made.written().unwrap(), source);
    }
    for source in [PAGE, "", "only words", "<h1>Hi", include_str!("../../cli/tests/pages/hostile.html")] {
        assert_eq!(page(source).written().unwrap(), source);
    }
}

/// Whatever somebody writes in a paragraph stays in it.
#[test]
fn words_never_reach_what_comes_after_them() {
    for (words, expected) in [
        ("<b>x", "<b>x</b>"),
        ("</section></p>x", "x"),
        ("x <!-- ", "x &lt;!-- "),
        ("<script>", "<script></script>"),
        ("<img src='", "&lt;img src='"),
        ("<b><i></b>", "<b><i></i></b><i></i>"),
        ("<</p>b>", "&lt;b>"),
        ("<plaintext>", "&lt;plaintext>"),
    ] {
        let mut hub = page("<section><p>Two</p></section><p>After</p>");
        let mut editor = Editor::open(&hub, 1);
        editor.writes("Two", words);
        editor.sends(&mut hub).unwrap();
        assert_eq!(hub.written().unwrap(), format!("<section><p>Two{expected}</p></section><p>After</p>"));
    }
}

/// Everyone changes, sends, hears and loses the connection in any order.
fn together(people: u64, seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let mut hub = page(PAGE);
    let mut editors: Vec<_> = (1..=people).map(|peer| Editor::open(&hub, peer)).collect();
    let mut passed_on: Vec<Vec<u8>> = Vec::new();
    let mut heard = vec![0; editors.len()];
    for round in 0..people * 12 {
        let one = random.usize(..editors.len());
        match random.u8(..10) {
            0..5 => editors[one].changes_a_page(&mut random),
            5..7 if editors[one].unsent().contains("\"ops\"") => {
                passed_on.push(editors[one].sends(&mut hub).unwrap().passed_on);
            }
            7..9 => {
                passed_on[heard[one]..].iter().for_each(|news| editors[one].hears(news));
                heard[one] = passed_on.len();
            }
            _ if round % 7 == 0 => {
                let base = hub.written().unwrap();
                let new = base.replace("</ul>", "<li>Agent</ul>").replace("One", "First");
                passed_on.push(hub.merge(&base, &new).unwrap());
                assert_eq!(hub.written().unwrap(), new);
            }
            _ => {
                let saved = hub.to_keep().unwrap().unwrap();
                hub = Document::open(Kind::Html, &saved, &[], 2000 + round).unwrap();
            }
        }
    }
    for editor in &mut editors {
        if editor.unsent().contains("\"ops\"") {
            passed_on.push(editor.sends(&mut hub).unwrap().passed_on);
        }
    }
    let end = hub.written().unwrap();
    for (editor, heard) in editors.iter().zip(heard) {
        passed_on[heard..].iter().for_each(|news| editor.hears(news));
        let theirs =
            Document::open(Kind::Html, &editor.doc.export(loro::ExportMode::Snapshot).unwrap(), &[], 9);
        assert_eq!(theirs.unwrap().written().unwrap(), end, "{people} people, seed {seed}");
    }
    // Somebody can go on with the file.
    assert_eq!(page(&end).written().unwrap(), end);
}

#[test]
fn two_people_end_up_with_the_same_page() {
    (0..120).for_each(|seed| together(2, seed));
}

#[test]
fn ten_people_end_up_with_the_same_page() {
    (0..15).for_each(|seed| together(10, seed));
}

#[test]
fn what_one_moves_still_gets_what_the_other_writes() {
    let mut hub = page("<section><p>A</p><p>B</p></section><footer><p>C</p></footer>");
    let (mut one, mut other) = (Editor::open(&hub, 1), Editor::open(&hub, 2));
    one.moves_after(one.part("A"), one.part("C"));
    other.writes("A", " and more");
    other.sends(&mut hub).unwrap();
    one.sends(&mut hub).unwrap();
    assert_eq!(
        hub.written().unwrap(),
        "<section><p>B</p></section><footer><p>C</p><p>A and more</p></footer>"
    );
    let (mut one, mut other) = (Editor::open(&hub, 3), Editor::open(&hub, 4));
    one.tree().mov(one.part("<section"), one.part("<footer")).unwrap();
    one.doc.commit();
    other.tree().mov(other.part("<footer"), other.part("<section")).unwrap();
    other.doc.commit();
    one.sends(&mut hub).unwrap();
    other.sends(&mut hub).unwrap();
    let end = hub.written().unwrap();
    assert!(["A and more", "B", "C"].iter().all(|words| end.contains(words)), "{end}");
}

#[test]
fn undo_brings_back_a_part_as_it_was() {
    let mut hub = page(PAGE);
    let (mut editor, mut other) = (Editor::open(&hub, 1), Editor::open(&hub, 2));
    let mut undo = UndoManager::new(&editor.doc);
    for part in ["<section", "<h1", "loose", "Tent"] {
        editor.removes(editor.part(part));
    }
    editor.adds(TreeParentId::Root, 0, "p", "New");
    editor.sends(&mut hub).unwrap();
    other.writes("Map", "s");
    let news = other.sends(&mut hub).unwrap();
    editor.hears(&news.passed_on);
    while undo.undo().unwrap() {
        editor.sends(&mut hub).unwrap();
    }
    assert_eq!(hub.written().unwrap(), PAGE.replace("Map", "Maps"));
    while undo.redo().unwrap() {
        editor.sends(&mut hub).unwrap();
    }
    assert!(!hub.written().unwrap().contains("section"));
}

#[test]
fn a_large_page_is_fast_enough() {
    let parts: String = (0..1_000)
        .flat_map(|n| {
            [
                "<section>\n  <h2>Part ".into(),
                n.to_string(),
                "</h2>\n  <p>Some words.</p>\n  <p>More</p><img src=\"a.png\">\n</section>\n".into(),
            ]
        })
        .collect();
    let begun = Instant::now();
    let mut hub = page(&parts);
    let opened = begun.elapsed();
    let size = hub.everything().unwrap().len();
    let mut editor = Editor::open(&hub, 1);
    editor.writes("Part 500", "!");
    let begun = Instant::now();
    editor.sends(&mut hub).unwrap();
    let changed = begun.elapsed();
    let begun = Instant::now();
    hub.size();
    let written = begun.elapsed();
    let begun = Instant::now();
    hub.merge(&parts, &parts.replace("Part 7<", "Part seven<")).unwrap();
    let all = [opened, changed, written, begun.elapsed()];
    // Much more than it takes, for a slow machine without optimization.
    assert!(all.iter().all(|time| time.as_secs() < 5), "{all:?}");
    assert!(size < 6 * parts.len(), "{size}");
    let many = "<p>a</p>".repeat(LARGEST / 8);
    assert_eq!(Document::new(Kind::Html, &many, 1).err().unwrap().code(), "too_large_to_edit");
}
