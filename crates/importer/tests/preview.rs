use crate::support::{Earlier, World};
use huxflux_importer::Counts;
use serde_json::json;

fn about(odd: &[huxflux_importer::Odd]) -> Vec<&str> {
    odd.iter().map(|one| one.about.as_str()).collect()
}

#[tokio::test]
async fn it_counts_what_is_new_and_changes_nothing() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({ "run_script": "npm start" }));
    earlier.agent("stays", "app", json!({}));
    earlier.clone_at("data/workspaces/app/stays");
    earlier.agent("moves", "app", json!({ "draft": "Later" }));
    earlier.agent("deleted", "app", json!({ "deleted_at": "2025-03-01T10:00:00Z" }));
    earlier.message("stays", "user", "a", 1, json!({}));
    earlier.message("moves", "user", "b", 1, json!({}));
    earlier.message("deleted", "user", "c", 1, json!({}));
    earlier.task("task", json!({}));
    let preview = world.preview(&earlier).await.unwrap();
    assert_eq!(preview.new, Counts { repositories: 1, conversations: 2, tasks: 1 });
    assert_eq!((preview.messages, preview.stay, preview.move_out), (2, 1, 1));
    assert_eq!(preview.odd, []);
    let left: Vec<_> = preview.left_out.iter().map(|one| (one.what.as_str(), one.count)).collect();
    let scripts = "Repositories with run or archive scripts, a preview address or an icon";
    assert_eq!(left, [("Deleted conversations", 1), ("Unsent drafts", 1), (scripts, 1)]);
    assert_eq!(world.agents().await, []);
    assert_eq!(world.hub.events_about("import").await, Vec::<String>::new());

    world.import(&earlier).await;
    let preview = world.preview(&earlier).await.unwrap();
    assert_eq!((preview.new, preview.messages), (Counts::default(), 0));
    assert_eq!(preview.already, Counts { repositories: 1, conversations: 2, tasks: 1 });
}

/// Rows that no program should have written, as after a crash or an edit by hand.
#[tokio::test]
async fn damaged_rows_are_told_and_imported_as_well_as_possible() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.repository(
        "missing",
        json!({ "path": "/nowhere/at/all", "setup_script": "cp $HUXFLUX_REPO/.env ." }),
    );
    earlier.agent("odd", "app", json!({ "provider": "opencode", "updated_at": "never" }));
    earlier.agent("lost", "gone", json!({}));
    earlier.message("odd", "user", "\u{1F600} å\u{0}\u{202E}", 1, json!({ "created_at": "yesterday" }));
    let answer = earlier.message("odd", "robot", "Yes", 2, json!({ "shared_files": "{" }));
    earlier.call(&answer, 0, json!({ "args": "{\"command", "tool": "" }));
    earlier.message("nobody", "user", "x", 1, json!({}));
    earlier.run("UPDATE messages SET content = x'ff41' WHERE id = 'odd-2'");
    let preview = world.preview(&earlier).await.unwrap();
    let expected = ["1 messages", "1 messages", "1 messages", "1 steps", "odd", "lost", "missing", "missing"];
    assert_eq!(about(&preview.odd), expected);

    let last = world.import(&earlier).await;
    assert_eq!(last.odd, []);
    let agent = world.agent("odd").await;
    assert_eq!(agent.harness, "claude");
    let said = world.said(agent.id).await;
    assert_eq!(said[0].1["text"], "\u{1F600} å\u{202E}");
    assert_eq!((&said[1].1["title"], &said[1].1["rawInput"]), (&json!("Tool"), &json!("{\"command")));
    assert_eq!(said[2].1["text"], "\u{FFFD}A");
    assert_eq!(world.said(world.agent("lost").await.id).await, []);
}

#[tokio::test]
async fn secrets_are_named_but_never_shown_or_kept() {
    let (world, earlier) = (World::new().await, Earlier::new());
    for (name, content) in [
        ("settings.json", r#"{"jiraApiToken":"made-up-1"}"#),
        ("config.json", r#"{"token":"made-up-2"}"#),
        ("proxy-auth.json", r#"{"token":"made-up-3"}"#),
        ("env", "KEY=made-up-4"),
    ] {
        tokio::fs::write(earlier.data().join(name), content).await.unwrap();
    }
    let preview = world.preview(&earlier).await.unwrap();
    let kinds: Vec<_> = preview.again.iter().map(|one| one.split(':').next().unwrap()).collect();
    assert_eq!(kinds, ["Your devices", "Jira", "Remote access", "Environment variables"]);
    let last = world.import(&earlier).await;
    assert!(!format!("{preview:?}{last:?}").contains("made-up"));
}

#[tokio::test]
async fn a_harness_that_is_missing_on_the_machine_is_told() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("one", "app", json!({ "provider": "gemini" }));
    assert_eq!(world.preview(&earlier).await.unwrap().odd, [], "it hasn't said what it has");
    let mut runner = world.hub.connect(world.machine).await;
    let known = |name: &str, installed| json!({ "name": name, "title": name, "installed": installed, "install": null, "sign_in": null });
    let harnesses = json!({ "harnesses": [known("gemini", false), known("claude", true)] });
    runner.say(huxflux_protocol::HARNESSES, &harnesses).await;
    assert_eq!(about(&world.preview(&earlier).await.unwrap().odd), ["gemini"]);
}
