//! Turns the browser's accessibility tree into short text, with a number for everything that can be used. Pure.

use std::{collections::HashMap, fmt::Write};

use serde::Deserialize;
use serde_json::Value;

/// Frames within frames go deep, and a page can make them as deep as it likes.
const DEEPEST: usize = 200;
const USABLE: [&str; 17] = [
    "button",
    "checkbox",
    "combobox",
    "link",
    "listbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "textbox",
    "treeitem",
];
const QUIET: [&str; 10] = [
    "none",
    "generic",
    "InlineTextBox",
    "RootWebArea",
    "MenuListPopup",
    "LineBreak",
    "ListMarker",
    "paragraph",
    "LabelText",
    "",
];
const SAID: [&str; 6] = ["checked", "disabled", "expanded", "level", "pressed", "selected"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    #[serde(rename = "nodeId")]
    id: String,
    #[serde(default)]
    ignored: bool,
    #[serde(default)]
    role: Worth,
    #[serde(default)]
    name: Worth,
    #[serde(default)]
    value: Worth,
    #[serde(default)]
    properties: Vec<Property>,
    #[serde(default)]
    child_ids: Vec<String>,
    #[serde(default, rename = "backendDOMNodeId")]
    element: Option<i64>,
}

#[derive(Default, Deserialize)]
struct Worth {
    #[serde(default)]
    value: Value,
}

#[derive(Deserialize)]
struct Property {
    name: String,
    value: Worth,
}

impl Worth {
    fn text(&self) -> String {
        match &self.value {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        }
    }
}

/// The text, and the elements that its numbers stand for, from 1.
pub(crate) fn as_text(nodes: Value) -> (String, Vec<i64>) {
    let nodes: Vec<Node> = serde_json::from_value(nodes).unwrap_or_default();
    let mut writer = Writer {
        known: nodes.iter().map(|node| (node.id.as_str(), node)).collect(),
        lines: String::new(),
        elements: Vec::new(),
    };
    if let Some(first) = nodes.first() {
        writer.known.remove(first.id.as_str());
        writer.walk(first, (0, 0), "");
    }
    (writer.lines, writer.elements)
}

struct Writer<'a> {
    known: HashMap<&'a str, &'a Node>,
    lines: String,
    elements: Vec<i64>,
}

impl Writer<'_> {
    /// `above` is what the line around it says already, such as the name of a button with this text.
    fn walk(&mut self, node: &Node, (depth, steps): (usize, usize), above: &str) {
        if steps > DEEPEST {
            return;
        }
        let role = node.role.text();
        let name = node.name.text().split_whitespace().collect::<Vec<_>>().join(" ");
        let (mut inside, mut said) = (depth, above.to_owned());
        let is_new = role != "StaticText" || (!name.is_empty() && !above.contains(&name));
        if !node.ignored && !QUIET.contains(&role.as_str()) && is_new {
            let value = node.value.text();
            self.line(node, &role, &name, &value, depth);
            inside += 1;
            said = format!("{name} {value}");
        }
        for child in &node.child_ids {
            // Taken out, so that a tree that bites its tail ends.
            if let Some(child) = self.known.remove(child.as_str()) {
                self.walk(child, (inside, steps + 1), &said);
            }
        }
    }

    fn line(&mut self, node: &Node, role: &str, name: &str, value: &str, depth: usize) {
        let shown = match role {
            "StaticText" => "text",
            "Iframe" => "another page inside, which you can only see in a screenshot",
            other => other,
        };
        let mut line = format!("{}- {shown}", "  ".repeat(depth));
        if !name.is_empty() {
            write!(line, " {}", Value::from(name)).ok();
        }
        for Property { name, value } in &node.properties {
            let value = value.text();
            if SAID.contains(&name.as_str()) && value != "false" {
                let is_plain = value == "true";
                line += " [";
                line += name;
                if !is_plain {
                    line += "=";
                    line += &value;
                }
                line.push(']');
            }
        }
        if let Some(element) = node.element.filter(|_| USABLE.contains(&role)) {
            self.elements.push(element);
            write!(line, " [ref=e{}]", self.elements.len()).ok();
        }
        if !value.is_empty() && value != name {
            write!(line, ": {}", Value::from(value)).ok();
        }
        if !self.lines.is_empty() {
            self.lines.push('\n');
        }
        self.lines += &line;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn node(id: &str, role: &str, name: &str, children: &[&str]) -> Value {
        json!({
            "nodeId": id, "role": { "value": role }, "name": { "value": name }, "childIds": children,
            "backendDOMNodeId": id.parse::<i64>().unwrap() * 10,
        })
    }

    #[test]
    fn what_can_be_used_gets_a_number_and_nothing_is_said_twice() {
        let mut field = node("4", "textbox", "Name", &[]);
        field["value"] = json!({ "value": "Ada \"x\"" });
        field["properties"] = json!([
            { "name": "disabled", "value": { "value": true } },
            { "name": "level", "value": { "value": 2 } },
            { "name": "checked", "value": { "value": "false" } },
            { "name": "url", "value": { "value": "secret" } },
        ]);
        let tree = json!([
            node("1", "RootWebArea", "Shop", &["2", "4", "5", "1"]),
            node("2", "button", " Send \n it ", &["3"]),
            node("3", "StaticText", "Send it", &["2"]),
            field,
            node("5", "Iframe", "", &[]),
        ]);
        let (text, elements) = as_text(tree);
        let expected = "- button \"Send it\" [ref=e1]\n\
                        - textbox \"Name\" [disabled] [level=2] [ref=e2]: \"Ada \\\"x\\\"\"\n\
                        - another page inside, which you can only see in a screenshot";
        assert_eq!((text.as_str(), elements), (expected, vec![20, 40]));
    }

    #[test]
    fn a_tree_that_makes_no_sense_ends() {
        let deep: Vec<_> =
            (0..10_000).map(|at| node(&at.to_string(), "list", "x", &[&(at + 1).to_string()])).collect();
        assert!(as_text(deep.into()).0.lines().count() <= DEEPEST + 1);
        assert_eq!(as_text(json!("no")), (String::new(), Vec::new()));
        assert_eq!(as_text(json!([{ "nodeId": "1", "childIds": ["1", "9"] }])).0, "");
    }
}
