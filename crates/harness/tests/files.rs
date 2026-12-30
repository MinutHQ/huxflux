use huxflux_harness::{AttachedFile, Message, Start};
use huxflux_kernel::CommandId;

use crate::session::{in_folder, start, talk};

#[tokio::test]
async fn files_arrive_in_the_form_that_the_agent_can_use() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a b.gif");
    tokio::fs::write(&path, "GIF").await.unwrap();
    let file = AttachedFile { path, name: "a.gif".into(), image_type: Some("image/gif".into()) };
    let message = |text: &str| Message { text: text.into(), files: vec![file.clone()], ..Message::default() };
    for (quirks, seen) in [("", "image/gif R0lG"), ("blind", "a.gif=GIF")] {
        let mut talk = talk(quirks).await;
        talk.session.prompt(message("files\nwait")).await.unwrap();
        talk.session.add(CommandId::generate(), message("more")).await.unwrap();
        assert_eq!(talk.rest().await.0, format!("{seen}heard more {seen}"));
    }
}

#[tokio::test]
async fn an_agent_hears_about_more_folders_if_it_knows_such() {
    let folder = std::env::temp_dir();
    let more = Start { more_folders: vec!["/files".into()], ..in_folder(&folder) };
    let again = Start { session: Some("ses-1".into()), ..more.clone() };
    for (quirks, options, expected) in
        [("", more.clone(), "[\"/files\"]"), ("", again, "[\"/files\"]"), ("one-folder", more, "null")]
    {
        assert_eq!(start(quirks, options).await.unwrap().finish("folders").await, expected);
    }
}
