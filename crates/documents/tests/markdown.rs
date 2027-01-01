use huxflux_documents::{Document, Kind, LARGEST};

use crate::support::{Editor, document};

/// Everyone changes, sends, hears and loses the connection in any order.
fn together(people: u64, seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let mut hub = document("# Title\n\nSome words.\n");
    let mut editors: Vec<_> = (1..=people).map(|peer| Editor::open(&hub, peer)).collect();
    let mut passed_on: Vec<Vec<u8>> = Vec::new();
    let mut heard = vec![0; editors.len()];
    for round in 0..people * 12 {
        let one = random.usize(..editors.len());
        match random.u8(..10) {
            0..5 => editors[one].does_anything(&mut random),
            5..7 if editors[one].unsent().contains("\"ops\"") => {
                passed_on.push(editors[one].sends(&mut hub).unwrap().passed_on);
            }
            7..9 => {
                for news in &passed_on[heard[one]..] {
                    editors[one].hears(news);
                }
                heard[one] = passed_on.len();
            }
            _ if round % 7 == 0 => {
                let base = hub.written().unwrap();
                passed_on.push(hub.merge(&base, &format!("{base}\nFrom an agent {round}.\n")).unwrap());
            }
            // The hub starts again from what it saved.
            _ => {
                hub = Document::open(Kind::Markdown, &hub.to_keep().unwrap().unwrap(), &[], 2000 + round)
                    .unwrap();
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
        for news in &passed_on[heard..] {
            editor.hears(news);
        }
        assert_eq!(editor.text().to_string(), end, "{people} people, seed {seed}");
    }
}

#[test]
fn two_people_end_up_with_the_same() {
    (0..150).for_each(|seed| together(2, seed));
}

#[test]
fn ten_people_end_up_with_the_same() {
    (0..40).for_each(|seed| together(10, seed));
}

#[test]
fn a_file_stays_letter_for_letter() {
    for source in
        ["", "\n", "a\r\nb\n\r\tc", "\u{feff}# Hi  \n* a\n+ b\n\n\n<b>x</b>", "1) *a*\n2) _b_\n&amp; \\* 🥾"]
    {
        let mut hub = document(source);
        assert_eq!(hub.written().unwrap(), source);
        let mut editor = Editor::open(&hub, 1);
        editor.types(0, "X");
        editor.sends(&mut hub).unwrap();
        assert_eq!(hub.written().unwrap(), format!("X{source}"));
    }
}

#[test]
fn the_version_of_an_agent_comes_into_what_people_write() {
    let mut hub = document("# Plan\n\nWe start on Monday.\n\nThe end.\n");
    let base = hub.written().unwrap();
    let mut editor = Editor::open(&hub, 1);
    editor.types(6, "!");
    let news = hub.merge(&base, "# Plan\n\nWe start on Friday.\n\nThe end.\nMore.\n").unwrap();
    editor.types(0, "My ");
    editor.sends(&mut hub).unwrap();
    editor.hears(&news);
    assert!(editor.text().to_string().ends_with("\n\nWe start on Friday.\n\nThe end.\nMore.\n"));
    assert!(editor.text().to_string().starts_with("My # Plan!\n"));
    assert_eq!(hub.written().unwrap(), editor.text().to_string());
    assert_eq!(hub.merge("a", "a").unwrap().len(), 0);
}

#[test]
fn somebody_who_was_away_gets_only_what_is_new() {
    let mut hub = document(&"Many words. ".repeat(5_000));
    let mut here = Editor::open(&hub, 1);
    let away = Editor::open(&hub, 2);
    let version = hub.version();
    here.types(3, "new ");
    here.sends(&mut hub).unwrap();
    let news = hub.since(&version).unwrap();
    assert!(news.len() < 500, "{}", news.len());
    away.hears(&news);
    assert_eq!(away.text().to_string(), here.text().to_string());
    assert_eq!(hub.since(b"\xff\xff\xff\xff\xff").unwrap_err().code(), "unknown_version");
}

#[test]
fn the_size_has_a_limit() {
    let code = |source: &str| Document::new(Kind::Markdown, source, 1).err().map(|error| error.code());
    assert_eq!(code(&"a".repeat(LARGEST)), None);
    assert_eq!(code(&"a".repeat(LARGEST + 1)), Some("too_large_to_edit"));
    assert_eq!(code("a\0"), Some("not_text"));
    let mut hub = document(&"a".repeat(LARGEST));
    assert_eq!(hub.size(), LARGEST);
    let mut editor = Editor::open(&hub, 1);
    editor.types(0, "b");
    editor.sends(&mut hub).unwrap();
    assert_eq!(hub.size(), LARGEST + 1);
}
