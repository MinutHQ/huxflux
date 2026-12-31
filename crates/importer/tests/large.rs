//! A measurement, not a check: `cargo test --release -p huxflux-importer --test all -- large --ignored --nocapture`.

use std::time::Instant;

use crate::support::{Earlier, World};
use serde_json::json;

/// The most memory this process has used, in MB.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    line.and_then(|line| line.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or_default() / 1024
}

#[ignore = "takes minutes"]
#[expect(clippy::print_stdout, reason = "the result")]
#[tokio::test]
async fn many_conversations() {
    let (world, earlier) = (World::new().await, Earlier::new());
    let (long, output) = ("Some words about the work. ".repeat(30), "fn main() {}\n".repeat(80));
    earlier.repository("app", json!({}));
    earlier.run("BEGIN");
    for agent in 0..2000 {
        let id = format!("agent {agent}");
        earlier.agent(&id, "app", json!({}));
        for turn in 0..125 {
            earlier.message(&id, "user", "Go on with the next part, please.", turn * 2, json!({}));
            let answer = earlier.message(&id, "assistant", &long, turn * 2 + 1, json!({ "thinking": "Hm." }));
            let call = json!({ "output_text": output, "args": r#"{"command":"cat a.rs"}"#, "preceding_text": "Now." });
            earlier.call(&answer, 0, call);
        }
    }
    earlier.run("COMMIT");
    earlier.database.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    let size = std::fs::metadata(earlier.data().join("huxflux.db")).unwrap().len() / 1024 / 1024;
    println!("{size} MB of data, {} MB of memory before", memory());
    let start = Instant::now();
    let preview = world.preview(&earlier).await.unwrap();
    println!("preview: {:?}, {} messages, {} MB", start.elapsed(), preview.messages, memory());
    let start = Instant::now();
    let last = world.import(&earlier).await;
    println!("import: {:?}, {} conversations, {} MB", start.elapsed(), last.done, memory());
    assert_eq!((last.imported.conversations, preview.messages), (2000, 500_000));
}
