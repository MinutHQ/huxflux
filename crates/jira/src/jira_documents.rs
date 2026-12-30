//! Jira keeps texts as trees of parts, the "Atlassian Document Format". Agents and people get Markdown.

use serde_json::{Value, json};

/// Deeper than this, nobody wrote it by hand.
const DEEPEST: usize = 20;

pub(crate) fn read(document: &Value) -> String {
    // Older texts can be plain.
    let text = document.as_str().map_or_else(|| blocks(document, DEEPEST), Into::into);
    text.trim().to_owned()
}

fn parts(part: &Value) -> impl Iterator<Item = &Value> {
    part.get("content").and_then(Value::as_array).into_iter().flatten()
}

fn kind(part: &Value) -> &str {
    part.get("type").and_then(Value::as_str).unwrap_or_default()
}

fn attribute<'a>(part: &'a Value, name: &str) -> &'a str {
    part.get("attrs").and_then(|all| all.get(name)).and_then(Value::as_str).unwrap_or_default()
}

fn blocks(part: &Value, deeper: usize) -> String {
    if deeper == 0 {
        return String::new();
    }
    let read = parts(part).map(|part| block(part, deeper - 1)).filter(|text| !text.is_empty());
    let between = if matches!(kind(part), "listItem" | "tableCell" | "tableHeader") { "\n" } else { "\n\n" };
    read.collect::<Vec<_>>().join(between)
}

fn block(part: &Value, deeper: usize) -> String {
    match kind(part) {
        "paragraph" => words(part),
        "heading" => {
            let level = part.pointer("/attrs/level").and_then(Value::as_u64).unwrap_or(1).clamp(1, 6);
            format!("{} {}", "#".repeat(usize::try_from(level).unwrap_or(1)), words(part))
        }
        "codeBlock" => format!("```{}\n{}\n```", attribute(part, "language"), words(part)),
        "bulletList" => list(part, deeper, |_| "- ".into()),
        "orderedList" => list(part, deeper, |index| format!("{}. ", index + 1)),
        "blockquote" => prefixed(&blocks(part, deeper), "> ", "> "),
        "rule" => "---".into(),
        "tableRow" => {
            let cells = parts(part).map(|cell| blocks(cell, deeper).replace('\n', " "));
            cells.collect::<Vec<_>>().join(" | ")
        }
        "table" => parts(part).map(|row| block(row, deeper)).collect::<Vec<_>>().join("\n"),
        _ if part.get("content").is_some() => blocks(part, deeper),
        _ => word(part),
    }
}

fn list(part: &Value, deeper: usize, mark: impl Fn(usize) -> String) -> String {
    let item = |(index, item): (usize, &Value)| {
        let mark = mark(index);
        prefixed(&blocks(item, deeper), &mark, &" ".repeat(mark.len()))
    };
    parts(part).enumerate().map(item).collect::<Vec<_>>().join("\n")
}

fn prefixed(text: &str, first: &str, others: &str) -> String {
    let line = |(index, line): (usize, &str)| format!("{}{line}", if index == 0 { first } else { others });
    text.lines().enumerate().map(line).collect::<Vec<_>>().join("\n")
}

fn words(part: &Value) -> String {
    parts(part).map(word).collect()
}

fn word(part: &Value) -> String {
    match kind(part) {
        "text" => {
            let text = part.get("text").and_then(Value::as_str).unwrap_or_default();
            let marks = part.get("marks").and_then(Value::as_array).into_iter().flatten();
            let link = marks.filter(|mark| kind(mark) == "link").map(|mark| attribute(mark, "href")).next();
            match link {
                Some(url) if !url.is_empty() && url != text => format!("[{text}]({url})"),
                _ => text.into(),
            }
        }
        "hardBreak" => "\n".into(),
        "mention" | "emoji" | "status" => attribute(part, "text").into(),
        "inlineCard" | "blockCard" | "embedCard" => attribute(part, "url").into(),
        "media" => format!("[file {}]", attribute(part, "alt")),
        _ => String::new(),
    }
}

/// Plain text, so nothing in it can notify people or become a macro.
pub(crate) fn write(text: &str) -> Value {
    let paragraph = |text: &str| {
        let mut content = Vec::new();
        for line in text.lines().filter(|line| !line.is_empty()) {
            if !content.is_empty() {
                content.push(json!({ "type": "hardBreak" }));
            }
            content.push(json!({ "type": "text", "text": line }));
        }
        json!({ "type": "paragraph", "content": content })
    };
    let paragraphs = text.split("\n\n").filter(|text| !text.trim().is_empty()).map(paragraph);
    json!({ "type": "doc", "version": 1, "content": paragraphs.collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_reads_as_it_looks() {
        let text = |text: &str| json!({ "type": "text", "text": text });
        let paragraph = |content: Value| json!({ "type": "paragraph", "content": content });
        let item = |content: Value| json!({ "type": "listItem", "content": content });
        let link = json!({ "type": "text", "text": "here",
            "marks": [{ "type": "strong" }, { "type": "link", "attrs": { "href": "https://x.example" } }] });
        let inner =
            json!({ "type": "bulletList", "content": [item(json!([paragraph(json!([text("in")]))]))] });
        let document = json!({ "type": "doc", "version": 1, "content": [
            { "type": "heading", "attrs": { "level": 2 }, "content": [text("Steps")] },
            { "type": "orderedList", "content": [
                item(json!([paragraph(json!([text("Look "), link])), inner])),
                item(json!([paragraph(json!([{ "type": "mention", "attrs": { "text": "@Ann" } }]))])),
            ] },
            { "type": "panel", "content": [paragraph(json!([text("a"), { "type": "hardBreak" }, text("b")]))] },
            { "type": "codeBlock", "attrs": { "language": "sh" }, "content": [text("make\ntest")] },
            { "type": "newer", "attrs": {} },
        ] });
        let expected = "## Steps\n\n1. Look [here](https://x.example)\n   - in\n2. @Ann\n\na\nb\n\n```sh\nmake\ntest\n```";
        assert_eq!(read(&document), expected);
        assert_eq!((read(&json!("plain ")), read(&Value::Null)), ("plain".into(), String::new()));
    }

    #[test]
    fn what_was_written_reads_the_same() {
        for text in ["One", "One\nTwo\n\nThree [~someone] {code}", "a\n\n\n\nb"] {
            assert_eq!(read(&write(text)), text.replace("\n\n\n\n", "\n\n"));
        }
    }

    #[test]
    fn a_text_without_an_end_is_cut() {
        let mut deep = json!({ "type": "paragraph", "content": [{ "type": "text", "text": "x" }] });
        for _ in 0..60 {
            deep = json!({ "type": "blockquote", "content": [deep] });
        }
        assert_eq!(read(&deep), "");
    }
}
