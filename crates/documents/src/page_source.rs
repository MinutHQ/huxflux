//! Reads the source of an HTML page the way a browser does, without changing a letter.

use std::ops::Range;

/// What is in these is no HTML.
const RAW: [&str; 8] = ["script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes"];
/// These have no end.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track",
    "wbr",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Start,
    End,
    /// Also a doctype, and everything else that a browser reads as a comment.
    Comment,
    /// What is in a script, a style and the like.
    Raw,
    /// It never ends, so nothing can come after it.
    Broken,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind,
    pub(crate) source: &'a str,
    /// Of a tag, in small letters.
    pub(crate) name: String,
}

pub(crate) fn is_void(name: &str) -> bool {
    VOID.contains(&name)
}

pub(crate) fn is_space(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c'))
}

/// All of them together are the source again.
pub(crate) fn tokens(source: &str) -> Vec<Token<'_>> {
    let (mut all, mut at, mut raw) = (Vec::new(), 0, None::<String>);
    while at < source.len() {
        let rest = source.get(at..).unwrap_or_default();
        let (kind, length) = match raw.take() {
            Some(name) => (Kind::Raw, end_of_raw(rest, &name)),
            None => next(rest),
        };
        let mut source = rest.get(..length).unwrap_or(rest);
        if source.is_empty() {
            continue;
        }
        let mut kind = kind;
        if kind == Kind::Start && name_in(source.get(1..).unwrap_or_default()) == "plaintext" {
            (kind, source) = (Kind::Broken, rest);
        }
        at += source.len();
        let name = match kind {
            Kind::Start => name_in(source.get(1..).unwrap_or_default()),
            Kind::End => name_in(source.get(2..).unwrap_or_default()),
            _ => String::new(),
        };
        if kind == Kind::Start && RAW.contains(&&*name) {
            raw = Some(name.clone());
        }
        all.push(Token { kind, source, name });
    }
    all
}

fn name_in(text: &str) -> String {
    let end = text.find(|letter: char| letter.is_ascii_whitespace() || matches!(letter, '/' | '>'));
    text.get(..end.unwrap_or(text.len())).unwrap_or_default().to_ascii_lowercase()
}

fn end_of_raw(rest: &str, name: &str) -> usize {
    let mut from = 0;
    while let Some(found) = rest.get(from..).and_then(|rest| rest.find("</")) {
        let at = from + found;
        let after = rest.get(at + 2..).unwrap_or_default();
        let is_end = after.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
        if is_end && name_in(after).len() == name.len() {
            return at;
        }
        from = at + 2;
    }
    rest.len()
}

/// What comes next, and how long it is.
fn next(rest: &str) -> (Kind, usize) {
    let Some(tag) = rest.strip_prefix('<') else {
        return (Kind::Text, rest.find('<').unwrap_or(rest.len()));
    };
    let starts_name = |text: &str| text.starts_with(|letter: char| letter.is_ascii_alphabetic());
    if starts_name(tag) {
        return tag_end(rest).map_or((Kind::Broken, rest.len()), |end| (Kind::Start, end));
    }
    if let Some(after) = tag.strip_prefix('/') {
        if starts_name(after) {
            return tag_end(rest).map_or((Kind::Broken, rest.len()), |end| (Kind::End, end));
        }
        return comment(rest, ">");
    }
    if let Some(inside) = rest.strip_prefix("<!--") {
        let at_once = [">", "->"].into_iter().find(|end| inside.starts_with(end));
        if let Some(end) = at_once {
            return (Kind::Comment, 4 + end.len());
        }
        let ends = ["-->", "--!>"].into_iter().filter_map(|end| Some(inside.find(end)? + end.len()));
        return ends.min().map_or((Kind::Broken, rest.len()), |end| (Kind::Comment, 4 + end));
    }
    if tag.starts_with(['!', '?']) {
        return comment(rest, ">");
    }
    // A sign that isn't the start of anything.
    (Kind::Text, 1 + tag.find('<').unwrap_or(tag.len()))
}

fn comment(rest: &str, end: &str) -> (Kind, usize) {
    rest.find(end).map_or((Kind::Broken, rest.len()), |at| (Kind::Comment, at + end.len()))
}

/// One attribute of a tag, as places in its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attribute {
    /// In small letters.
    pub(crate) name: String,
    /// With its value and quotes.
    pub(crate) all: Range<usize>,
    /// Without quotes.
    pub(crate) value: Option<Range<usize>>,
}

/// The attributes of a tag that is complete, and where another one can come.
pub(crate) fn attributes(tag: &str) -> Option<(Vec<Attribute>, usize)> {
    let bytes = tag.as_bytes();
    let is = |at: usize, wanted: &[u8]| bytes.get(at).is_some_and(|byte| wanted.contains(byte));
    let skip = |mut at: usize, wanted: &[u8]| {
        while is(at, wanted) {
            at += 1;
        }
        at
    };
    let until = |mut at: usize, wanted: &[u8]| {
        while at < bytes.len() && !is(at, wanted) {
            at += 1;
        }
        at
    };
    let (space, mut all) = (b" \t\n\r\x0c", Vec::new());
    let mut at = until(1, b" \t\n\r\x0c/>");
    loop {
        let before = at;
        at = skip(at, b" \t\n\r\x0c/");
        if is(at, b">") {
            return Some((all, before));
        }
        if at >= bytes.len() {
            return None;
        }
        // An equals sign at the start belongs to the name.
        let (start, name_end) = (at, until(at + 1, b" \t\n\r\x0c/>="));
        let name = tag.get(start..name_end)?.to_ascii_lowercase();
        at = name_end;
        let equals = skip(name_end, space);
        let mut value = None;
        if is(equals, b"=") {
            at = skip(equals + 1, space);
            if let Some(quote @ (b'"' | b'\'')) = bytes.get(at) {
                let end = until(at + 1, &[*quote]);
                if end >= bytes.len() {
                    return None;
                }
                value = Some(at + 1..end);
                at = end + 1;
            } else if is(at, b">") {
                value = Some(at..at);
            } else {
                let end = until(at, b" \t\n\r\x0c>");
                value = Some(at..end);
                at = end;
            }
        }
        all.push(Attribute { name, all: start..at, value });
    }
}

/// Where a tag ends, if it does.
fn tag_end(rest: &str) -> Option<usize> {
    let (_, end) = attributes(rest)?;
    Some(end + rest.get(end..)?.find('>')? + 1)
}

/// The same, so that nothing in it can reach beyond its end: each element in it ends, and each end has a start.
pub(crate) fn closed(words: &str) -> String {
    let (mut whole, mut open) = (String::with_capacity(words.len()), Vec::<Token<'_>>::new());
    for token in tokens(words) {
        match token.kind {
            Kind::Broken => {
                // Shown as it is, not read.
                whole.push_str(&token.source.replace('<', "&lt;"));
            }
            Kind::Start => {
                whole.push_str(token.source);
                if !is_void(&token.name) {
                    open.push(token);
                }
            }
            Kind::End => {
                let Some(place) = open.iter().rposition(|start| start.name == token.name) else {
                    // What comes next can't become a tag with it.
                    if whole.ends_with('<') {
                        whole.pop();
                        whole.push_str("&lt;");
                    }
                    continue;
                };
                let crossed = open.split_off(place + 1);
                open.pop();
                crossed.iter().rev().for_each(|start| end(&mut whole, &start.name));
                whole.push_str(token.source);
                // They go on after it.
                for start in crossed {
                    whole.push_str(start.source);
                    open.push(start);
                }
            }
            Kind::Text | Kind::Comment | Kind::Raw => whole.push_str(token.source),
        }
    }
    open.iter().rev().for_each(|start| end(&mut whole, &start.name));
    whole
}

/// What is before an end tag, and the tag. A comment before an end that isn't there can look like one.
pub(crate) fn split_close(close: &str) -> (&str, &str) {
    let all = tokens(close);
    let tag = all.last().filter(|last| last.kind == Kind::End).map_or("", |last| last.source);
    close.split_at(close.len() - tag.len())
}

pub(crate) fn end(whole: &mut String, name: &str) {
    whole.push_str("</");
    whole.push_str(name);
    whole.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Vec<(Kind, &str)> {
        tokens(source).iter().map(|token| (token.kind, token.source)).collect()
    }

    #[test]
    fn tags_end_where_a_browser_ends_them() {
        use Kind::{Broken, Comment, End, Raw, Start, Text};
        for (source, expected) in [
            ("a < b <3 <b>", vec![(Text, "a "), (Text, "< b "), (Text, "<3 "), (Start, "<b>")]),
            ("<a title='>' x=\"<b>\">", vec![(Start, "<a title='>' x=\"<b>\">")]),
            ("<a x=a\">b", vec![(Start, "<a x=a\">"), (Text, "b")]),
            ("<a \"x>y\">", vec![(Start, "<a \"x>"), (Text, "y\">")]),
            ("</P >", vec![(End, "</P >")]),
            ("<b><plaintext></b>", vec![(Start, "<b>"), (Broken, "<plaintext></b>")]),
            ("</ p></>", vec![(Comment, "</ p>"), (Comment, "</>")]),
            (
                "<!-- > --><!doctype html><?a?>",
                vec![(Comment, "<!-- > -->"), (Comment, "<!doctype html>"), (Comment, "<?a?>")],
            ),
            ("<!--><!--->", vec![(Comment, "<!-->"), (Comment, "<!--->")]),
            (
                "<SCRIPT>'</scriptx>' <b></script >",
                vec![(Start, "<SCRIPT>"), (Raw, "'</scriptx>' <b>"), (End, "</script >")],
            ),
            ("<style></style>", vec![(Start, "<style>"), (End, "</style>")]),
            ("x<a href='", vec![(Text, "x"), (Broken, "<a href='")]),
            ("<!-- x", vec![(Broken, "<!-- x")]),
        ] {
            assert_eq!(read(source), expected, "{source}");
        }
    }

    #[test]
    fn attributes_are_found_in_any_form() {
        let tag = "<a  HREF = 'x' b c=d/ =e =f / g=\"\"/>";
        let (all, end) = attributes(tag).unwrap();
        let read: Vec<_> = all
            .iter()
            .map(|one| {
                (&*one.name, tag.get(one.all.clone()).unwrap(), one.value.clone().and_then(|v| tag.get(v)))
            })
            .collect();
        let expected = [
            ("href", "HREF = 'x'", Some("x")),
            ("b", "b", None),
            ("c", "c=d/", Some("d/")),
            ("=e", "=e =f", Some("f")),
            ("g", "g=\"\"", Some("")),
        ];
        assert_eq!((read, tag.get(end..).unwrap()), (expected.to_vec(), "/>"));
        assert_eq!(attributes("<a x='>"), None);
    }

    #[test]
    fn nothing_reaches_out_of_words() {
        for (words, expected) in [
            ("a <b>b</b> <br>&lt;", "a <b>b</b> <br>&lt;"),
            ("a <b>b", "a <b>b</b>"),
            ("a</b></p> b", "a b"),
            ("a <</b>b>", "a &lt;b>"),
            ("<b class=x>a<i>b</b>c</i>", "<b class=x>a<i>b</i></b><i>c</i>"),
            ("a <!-- b", "a &lt;!-- b"),
            ("a <a href='<b>", "a &lt;a href='&lt;b>"),
            ("<script>a", "<script>a</script>"),
            ("<plaintext>a", "&lt;plaintext>a"),
        ] {
            assert_eq!(closed(words), expected);
            assert_eq!(closed(expected), expected);
        }
    }
}
