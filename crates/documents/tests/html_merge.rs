//! What an agent made meanwhile comes into the page that people edit.

use crate::{pages::page, support::Editor};

const PAGE: &str = "<body>\n<h1>Trip</h1>\n<section>\n  <p>We leave on Friday.</p>\n  <p>Bring a tent.</p>\n</section>\n\
<ul>\n  <li>Ada</li>\n  <li>Grace</li>\n</ul>\n<p>The end.</p>\n</body>\n";

fn merged(change: impl Fn(&Editor), new: &str) -> String {
    let mut hub = page(PAGE);
    let mut editor = Editor::open(&hub, 1);
    change(&editor);
    editor.sends(&mut hub).unwrap();
    hub.merge(PAGE, new).unwrap();
    hub.written().unwrap()
}

#[test]
fn both_changes_are_in_the_page() {
    let with = |old: &str, new: &str| PAGE.replace(old, new);
    let both = |one: (&str, &str), other: (&str, &str)| PAGE.replace(one.0, one.1).replace(other.0, other.1);
    let writes = |after: &'static str, new: &'static str| move |editor: &Editor| editor.writes(after, new);
    // In two parts, in one part, and in the same words.
    assert_eq!(
        merged(writes("tent", "!"), &with("Friday", "Monday")),
        both(("tent", "tent!"), ("Friday", "Monday"))
    );
    assert_eq!(
        merged(writes("We", " all"), &with("Friday", "Monday")),
        both(("We", "We all"), ("Friday", "Monday"))
    );
    // Something new, next to what somebody changes.
    let item = with("Grace</li>", "Grace</li>\n  <li>Agent</li>");
    assert_eq!(merged(writes("Grace", " H."), &item), item.replace("Grace", "Grace H."));
    // A style of the agent, and one of a person.
    let styled = with("<h1>", "<h1 class=\"big\">");
    let red = |editor: &Editor| editor.sets(editor.part("<h1"), "s:color", Some("red"));
    assert_eq!(merged(red, &styled), with("<h1>", "<h1 class=\"big\" style=\"color: red\">"));
    // It is another element now.
    assert_eq!(merged(writes("Trip", "s"), &with("h1>", "h2>")), both(("h1>", "h2>"), ("Trip", "Trips")));
}

#[test]
fn what_was_moved_keeps_what_somebody_writes() {
    let section = PAGE.get(PAGE.find("\n<section").unwrap()..PAGE.find("\n<ul").unwrap()).unwrap();
    let moved = PAGE.replace(section, "").replace("</ul>", &format!("</ul>{section}"));
    let end = merged(|editor| editor.writes("tent", " for two"), &moved);
    assert_eq!(end, moved.replace("tent", "tent for two"));
    // Also the other way round.
    let end = merged(
        |editor| editor.moves_after(editor.part("<section"), editor.part("<ul")),
        &PAGE.replace("Friday", "Monday"),
    );
    assert_eq!(end, moved.replace("Friday", "Monday"));
}

#[test]
fn what_somebody_moved_elsewhere_takes_nothing_new_with_it() {
    let new = PAGE.replace("Ada</li>", "Ada</li>\n  <li>Agent</li>");
    let end = merged(|editor| editor.moves_after(editor.part("Ada"), editor.part("tent")), &new);
    let item = "\n  <li>Ada</li>";
    assert_eq!(end, new.replace(item, "").replace("tent.</p>", &format!("tent.</p>{item}")));
}

#[test]
fn two_that_are_moved_into_each_other_are_both_still_there() {
    let section = PAGE.get(PAGE.find("\n<section").unwrap()..PAGE.find("\n<ul").unwrap()).unwrap();
    let new = PAGE.replace(section, "").replace("Grace</li>", &format!("Grace</li>{section}"));
    let end = merged(|editor| editor.moves_after(editor.part("<ul"), editor.part("tent")), &new);
    for words in ["tent", "Friday", "Ada", "Grace"] {
        assert_eq!(end.matches(words).count(), 1, "{end}");
    }
}

#[test]
fn nothing_that_somebody_changed_is_removed() {
    let line = "\n  <p>Bring a tent.</p>";
    let end = merged(|editor| editor.writes("tent", " for two"), &PAGE.replace(line, ""));
    assert_eq!(end, PAGE.replace("tent", "tent for two"));
    assert_eq!(merged(|_| (), &PAGE.replace(line, "")), PAGE.replace(line, ""));
    // What a person removed stays away.
    let end = merged(|editor| editor.removes(editor.part("tent")), &PAGE.replace("Friday", "Monday"));
    assert_eq!(end, PAGE.replace(line, "").replace("Friday", "Monday"));
}

#[test]
fn without_changes_of_people_it_is_exactly_the_file_of_the_agent() {
    let pieces: Vec<&str> = PAGE.split_inclusive('\n').collect();
    let extra = ["<div>", "</div>", "<p>x", "y<br>", "<!-- z -->", "<svg></svg>", "</ul>", "<li>"];
    let mut random = fastrand::Rng::with_seed(5);
    for _ in 0..800 {
        let mut lines = pieces.clone();
        for _ in 0..random.usize(1..5) {
            let (one, other) = (random.usize(..lines.len()), random.usize(..lines.len()));
            match random.u8(..4) {
                0 => lines.swap(one, other),
                1 => drop(lines.remove(one)),
                2 => lines.insert(one, extra[random.usize(..extra.len())]),
                _ => lines[one] = lines[other],
            }
        }
        let new = lines.concat();
        let mut hub = page(PAGE);
        let editor = Editor::open(&hub, 1);
        editor.hears(&hub.merge(PAGE, &new).unwrap());
        assert_eq!(hub.written().unwrap(), new);
        assert!(hub.to_keep().unwrap().is_some());
    }
}

/// Small changes come as small ones, or everybody would lose their place.
#[test]
fn a_new_version_moves_only_what_is_different() {
    let mut hub = page(PAGE);
    let editor = Editor::open(&hub, 1);
    let before = editor.parts();
    let new = PAGE.replace("Friday", "Monday").replace("<li>Ada", "<li>Everyone</li>\n  <li>Ada");
    editor.hears(&hub.merge(PAGE, &new).unwrap());
    let after = editor.parts();
    assert_eq!(after.len(), before.len() + 1);
    assert!(before.iter().all(|part| after.contains(part)));
}

#[test]
fn a_page_can_become_a_very_different_one() {
    let mut hub = page(PAGE);
    let mut editor = Editor::open(&hub, 1);
    editor.writes("tent", " for two");
    editor.sends(&mut hub).unwrap();
    let words: String = (0..300)
        .flat_map(|n| {
            ["<article><h3>".into(), n.to_string(), "</h3><p>Nothing like before.</p></article>".into()]
        })
        .collect();
    hub.merge(PAGE, &format!("<html><head><title>x</title></head><body>{words}</body></html>")).unwrap();
    let end = hub.written().unwrap();
    assert!(
        end.contains(" for two") && end.contains("<h3>299</h3>") && end.starts_with("<html><head>"),
        "{end}"
    );
}

/// As many parts as a page can have, in another order, so that as much as possible has to be compared.
#[test]
fn a_shuffled_page_does_not_keep_the_hub_busy() {
    let mut lines: Vec<String> = (0..6_000).map(|n| format!("<p>Paragraph {n} of many</p>\n")).collect();
    let old = lines.concat();
    fastrand::Rng::with_seed(1).shuffle(&mut lines);
    let (new, mut hub) = (lines.concat(), page(&old));
    let mut editor = Editor::open(&hub, 1);
    editor.writes("Paragraph 77 of", " so");
    editor.sends(&mut hub).unwrap();
    let begun = std::time::Instant::now();
    hub.merge(&old, &new).unwrap();
    let took = begun.elapsed();

    assert!(took.as_secs() < 10, "{took:?}");
    let (end, expected) = (hub.written().unwrap(), new.replace("Paragraph 77 of", "Paragraph 77 of so"));
    let first = end.lines().zip(expected.lines()).find(|(one, other)| one != other);
    assert!(end == expected, "{first:?}");
}
