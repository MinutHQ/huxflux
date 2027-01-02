//! Chats that the scripted agent had in a terminal, before anybody used this hub. They can be imported.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Context;
use huxflux_testkit::fake_saved::{saved, words};
use serde_json::{Value, json};

use crate::{
    example_clean::HOME,
    example_repositories::{begin_branch, make},
};

/// Returns the file that the scripted agent reads them from.
pub(crate) fn write(folder: &Path) -> anyhow::Result<PathBuf> {
    let file = folder.join("saved-chats.json");
    if file.exists() {
        return Ok(file);
    }
    // Its own, so that the repositories of the story stay as they are.
    let code = make(folder, "recipe-box")?;
    begin_branch(&code, "print-view")?;
    let notes = folder.join(HOME).join("notes");
    fs::create_dir_all(&notes)?;
    let (code, notes) = (text(&code)?, text(&notes)?);
    let chats = [
        saved("saved-print-view", code, "Print a recipe on one page", &print_view()),
        saved("saved-units", code, "Cups or grams?", &units()),
        saved("saved-letter", notes, "Letter to the allotment club", &letter()),
        saved("saved-old", "/home/robin/old-laptop/blog", "Move the blog", &blog()),
    ];
    fs::write(&file, serde_json::to_vec(&chats)?)?;
    Ok(file)
}

fn text(path: &Path) -> anyhow::Result<&str> {
    path.to_str().context("the folder has a name that isn't text")
}

fn thought(text: &str) -> Value {
    let content = json!({ "type": "text", "text": text });
    json!({ "sessionUpdate": "agent_thought_chunk", "content": content })
}

fn call(id: &str, title: &str, kind: &str, output: &str) -> Value {
    json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": title, "kind": kind, "status": "completed",
        "rawOutput": output, "content": [{ "type": "content", "content": { "type": "text", "text": output } }] })
}

fn print_view() -> Vec<Value> {
    vec![
        words("user", "1", "A recipe should fit on one page when I print it."),
        thought("The styles have no rules for printing yet."),
        words("agent", "2", "I'll look at the styles first."),
        call("1", "Read styles/colors.css", "read", ":root {\n  --background: #ffffff;\n}"),
        call("2", "Edit styles/print.css", "edit", "Done"),
        words(
            "agent",
            "3",
            "Recipes print on one page now. Pictures are left out, and the steps have two columns.",
        ),
        words("user", "4", "Nice. Can the shopping list be next to it?"),
        words("agent", "5", "Yes. On A4 there is room on the right. Shall I add it?"),
    ]
}

fn units() -> Vec<Value> {
    vec![
        words("user", "1", "Should the app show cups or grams?"),
        words("agent", "2", "Both. Save grams, and show what the reader chose."),
    ]
}

fn letter() -> Vec<Value> {
    vec![
        words("user", "1", "Write a short letter that asks for a second water tap."),
        words(
            "agent",
            "2",
            "Dear all,\n\nin dry weeks there is a queue at the tap. A second one would help.\n\nRobin",
        ),
    ]
}

fn blog() -> Vec<Value> {
    vec![
        words("user", "1", "Move my blog to the new server."),
        words("agent", "2", "It is there now. The old address leads to the new one."),
    ]
}
