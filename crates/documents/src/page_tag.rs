//! Changes attributes and styles of a start tag, and leaves every other letter of it alone.

use std::collections::BTreeMap;

use crate::page_source::{Attribute, Kind, attributes, tokens};

/// What an editor changes of an element, by its key in the document. `None` takes it away.
pub(crate) type Changes = BTreeMap<String, Option<String>>;

const ATTRIBUTE: &str = "a:";
const STYLE: &str = "s:";
const ATTRIBUTES: [&str; 5] = ["alt", "href", "src", "srcset", "title"];
const STYLES: [&str; 20] = [
    "background-color",
    "background-image",
    "border-radius",
    "color",
    "display",
    "font-size",
    "font-weight",
    "gap",
    "line-height",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-width",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "text-align",
    "width",
];
/// A picture can be in it as a whole.
const LARGEST_ATTRIBUTE: usize = 2 * 1024 * 1024;

/// Whether an editor may say this about an element.
pub(crate) fn is_change(key: &str, value: Option<&str>) -> bool {
    if let Some(name) = key.strip_prefix(ATTRIBUTE) {
        return ATTRIBUTES.contains(&name) && value.is_none_or(|value| is_attribute(name, value));
    }
    let Some(name) = key.strip_prefix(STYLE) else { return false };
    STYLES.contains(&name) && value.is_none_or(is_style)
}

fn is_attribute(name: &str, value: &str) -> bool {
    if value.len() > LARGEST_ATTRIBUTE || value.contains('\0') {
        return false;
    }
    // A browser ignores space and control characters in the scheme.
    let start: String = value.chars().filter(|letter| *letter > ' ').take(16).collect();
    let start = start.to_ascii_lowercase();
    let can_run = ["javascript:", "vbscript:"].iter().any(|scheme| start.starts_with(scheme));
    !(can_run || name == "href" && start.starts_with("data:"))
}

/// A plain value: nothing that loads something, and nothing that ends it.
fn is_style(value: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || " #%.,()-+/".contains(letter);
    (1..=100).contains(&value.len())
        && value.chars().all(is_plain)
        && !value.to_ascii_lowercase().contains("url")
}

/// The name in a text that is exactly one start tag.
pub(crate) fn name_of(open: &str) -> Option<String> {
    only(open, Kind::Start)
}

pub(crate) fn end_name(close: &str) -> Option<String> {
    only(close, Kind::End)
}

fn only(source: &str, kind: Kind) -> Option<String> {
    let all = tokens(source);
    let [tag] = &*all else { return None };
    (tag.kind == kind).then(|| tag.name.clone())
}

pub(crate) fn changed(open: &str, changes: &Changes) -> String {
    let mut tag = open.to_owned();
    for (key, value) in changes {
        if let Some(name) = key.strip_prefix(ATTRIBUTE) {
            set(&mut tag, name, value.as_deref());
        } else if let Some(name) = key.strip_prefix(STYLE) {
            style(&mut tag, name, value.as_deref());
        }
    }
    tag
}

/// The last one counts for an editor, and the first one for a browser. Both are the same unless the page is wrong.
fn find(tag: &str, name: &str) -> Option<Attribute> {
    attributes(tag)?.0.into_iter().find(|one| one.name == name)
}

fn escaped(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn set(tag: &mut String, name: &str, value: Option<&str>) {
    let new = value.map(|value| format!("{name}=\"{}\"", escaped(value)));
    replace(tag, name, new);
}

fn replace(tag: &mut String, name: &str, new: Option<String>) {
    match (find(tag, name), new) {
        (Some(old), Some(new)) => tag.replace_range(old.all, &new),
        (Some(old), None) => {
            let before = tag.get(..old.all.start).unwrap_or_default();
            let start = before.trim_ascii_end().len();
            tag.replace_range(start..old.all.end, "");
        }
        (None, Some(new)) => {
            if let Some((_, end)) = attributes(tag) {
                tag.insert_str(end, &format!(" {new}"));
            }
        }
        (None, None) => {}
    }
}

fn style(tag: &mut String, name: &str, value: Option<&str>) {
    let old = find(tag, "style")
        .and_then(|one| one.value)
        .and_then(|at| Some((tag.get(at.clone())?.to_owned(), at)));
    let Some((source, at)) = old else {
        if let Some(value) = value {
            replace(tag, "style", Some(format!("style=\"{name}: {value}\"")));
        }
        return;
    };
    let is_quoted = tag.as_bytes().get(at.end).is_some_and(|end| matches!(end, b'"' | b'\''))
        && at.start > 0
        && tag.as_bytes().get(at.start - 1) == tag.as_bytes().get(at.end);
    // Letter for letter, unless that could be read in another way.
    if is_quoted && !source.contains('&') {
        let new = with_declaration(&source, name, value);
        tag.replace_range(at, &new);
    } else {
        let new = with_declaration(&plain(&source), name, value);
        set(tag, "style", Some(&new));
    }
}

fn plain(value: &str) -> String {
    [
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&apos;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(value.to_owned(), |value, (from, to)| value.replace(from, to))
}

fn with_declaration(style: &str, name: &str, value: Option<&str>) -> String {
    let (mut whole, mut is_there) = (String::with_capacity(style.len() + 32), false);
    let declarations = declarations(style);
    let is_this =
        |one: &str| one.split_once(':').is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name));
    let last = declarations.iter().rposition(|one| is_this(one));
    for (place, one) in declarations.iter().enumerate() {
        let end = if one.ends_with(';') { ";" } else { "" };
        match (one.split_once(':'), value) {
            (Some((key, _)), Some(value)) if Some(place) == last => {
                is_there = true;
                whole.extend([key, ": ", value, end]);
            }
            _ if is_this(one) && (value.is_none() || Some(place) != last) => {}
            _ => whole.push_str(one),
        }
    }
    let Some(value) = value.filter(|_| !is_there) else { return whole };
    let before = whole.trim_ascii_end();
    let sign = if before.is_empty() || before.ends_with(';') { "" } else { ";" };
    let space = if before.is_empty() { "" } else { " " };
    format!("{before}{sign}{space}{name}: {value}")
}

/// Each with its semicolon.
fn declarations(style: &str) -> Vec<&str> {
    let (mut all, mut start, mut depth, mut quote) = (Vec::new(), 0, 0_usize, None);
    for (at, letter) in style.char_indices() {
        match (quote, letter) {
            (Some(end), _) if letter == end => quote = None,
            (None, '"' | '\'') => quote = Some(letter),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                all.extend(style.get(start..=at));
                start = at + 1;
            }
            _ => {}
        }
    }
    all.extend(style.get(start..).filter(|rest| !rest.is_empty()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(open: &str, key: &str, value: Option<&str>) -> String {
        changed(open, &Changes::from([(key.to_owned(), value.map(str::to_owned))]))
    }

    #[test]
    fn only_what_was_changed_is_written_anew() {
        for (open, key, value, expected) in [
            (
                "<IMG  SRC=a.png alt='x'  >",
                "a:src",
                Some("b & c.png"),
                "<IMG  src=\"b &amp; c.png\" alt='x'  >",
            ),
            ("<img src=a.png/>", "a:alt", Some("\"Hi\""), "<img src=a.png/ alt=\"&quot;Hi&quot;\">"),
            ("<img src='a' />", "a:alt", Some(""), "<img src='a' alt=\"\" />"),
            ("<a  title=x href=y>", "a:title", None, "<a href=y>"),
            ("<p>", "s:color", Some("#fff"), "<p style=\"color: #fff\">"),
            (
                "<p style='COLOR : red;margin:0'>",
                "s:color",
                Some("blue"),
                "<p style='COLOR : blue;margin:0'>",
            ),
            ("<p style='margin:0'>", "s:color", Some("blue"), "<p style='margin:0; color: blue'>"),
            ("<p style='margin:0; '>", "s:color", Some("blue"), "<p style='margin:0; color: blue'>"),
            ("<p style='color:red;margin:0'>", "s:color", None, "<p style='margin:0'>"),
            ("<p style=color:red>", "s:color", Some("blue"), "<p style=\"color: blue\">"),
            (
                "<p style=\"background:url('a;color:b')\">",
                "s:color",
                Some("red"),
                "<p style=\"background:url('a;color:b'); color: red\">",
            ),
            (
                "<p style=\"font:&quot;A;B&quot;\">",
                "s:color",
                Some("red"),
                "<p style=\"font:&quot;A;B&quot;; color: red\">",
            ),
            ("<p class=x>", "s:color", None, "<p class=x>"),
        ] {
            assert_eq!(with(open, key, value), expected, "{open}");
            assert!(name_of(expected).is_some());
        }
    }

    #[test]
    fn nothing_that_runs_or_loads_can_be_set() {
        for (key, value) in [
            ("a:href", "https://example.com"),
            ("a:href", "#top"),
            ("a:src", "data:image/png;base64,AA"),
            ("s:color", "rgb(1, 2, 3)"),
            ("s:width", "calc(50% + 1rem)"),
        ] {
            assert!(is_change(key, Some(value)) && is_change(key, None), "{key} {value}");
        }
        for (key, value) in [
            ("a:onclick", "x"),
            ("a:href", " java\nscript:alert(1)"),
            ("a:href", "data:text/html,x"),
            ("a:style", "x"),
            ("s:color", "red; position: fixed"),
            ("s:color", "red}"),
            ("s:background-image", "url(x)"),
            ("s:background-image", "\\75rl(x)"),
            ("s:position", "fixed"),
            ("s:color", ""),
            ("color", "red"),
        ] {
            assert!(!is_change(key, Some(value)), "{key} {value}");
        }
    }
}
