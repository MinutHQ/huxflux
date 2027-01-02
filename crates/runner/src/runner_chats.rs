//! Chats that the user had with a harness on this machine, without the hub.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use huxflux_harness::{Archive, Said, SavedConversation};
use huxflux_kernel::{Account, Error, Result};
use huxflux_protocol::{
    ChatEntry, ChatList, ChatOnMachine, ChatPart, ChatRepository, ListChats, ReadChat, has_words,
};
use serde_json::{Value, json};
use tokio::{fs, sync::Semaphore};

use crate::runner_commands::{Tools, lock};

/// Each one is a program that takes memory while it runs.
const AT_ONCE: usize = 2;
/// A user who works only here could have many pages without a chat.
const MOST_PAGES: usize = 20;
/// Of a search, for one answer.
const ENOUGH: usize = 50;
/// Then the user sees what was found until now.
const LONGEST_SEARCH: Duration = Duration::from_secs(5);
/// In bytes, for one answer. A single entry that is longer loses its content.
const LARGEST: usize = 4 * 1024 * 1024;
const KEPT: Duration = Duration::from_mins(2);
const TOO_LARGE: &str = "This is too large to be imported.";

pub(crate) struct Chats {
    tools: Arc<Tools>,
    places: Semaphore,
    /// The last one that didn't fit into one answer, until its rest was asked for.
    open: Mutex<Option<OpenChat>>,
}

struct OpenChat {
    which: (String, Account, String),
    entries: Arc<Vec<ChatEntry>>,
    read_at: Instant,
}

/// What is known about a folder, and whether it is there.
type Found = (bool, Option<ChatRepository>);

impl Chats {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        Self { tools, places: Semaphore::new(AT_ONCE), open: Mutex::default() }
    }

    pub(crate) async fn list(
        &self,
        ListChats { harness, account, after, text }: ListChats,
    ) -> Result<ChatList> {
        let _place = self.places.acquire().await.map_err(Error::internal)?;
        let mut archive = self.archive(&harness, account).await?;
        let (mut list, mut folders) = (ChatList { chats: Vec::new(), next: after }, HashMap::new());
        let (begun, mut pages) = (Instant::now(), 0);
        loop {
            let page = archive.list(list.next.as_deref()).await?;
            list.next = page.next;
            for one in page.found {
                let folder = one.folder.to_string_lossy();
                if text.as_deref().is_some_and(|text| !has_words(text, one.title.as_deref(), &folder)) {
                    continue;
                }
                if !self.is_own(&one.folder).await {
                    list.chats.push(self.described(one, &mut folders).await);
                }
            }
            pages += 1;
            let is_enough = match &text {
                Some(_) => list.chats.len() >= ENOUGH || begun.elapsed() > LONGEST_SEARCH,
                None => !list.chats.is_empty() || pages >= MOST_PAGES,
            };
            if is_enough || list.next.is_none() {
                break;
            }
        }
        Ok(list)
    }

    pub(crate) async fn read(&self, wanted: ReadChat) -> Result<ChatPart> {
        let ReadChat { harness, account, session, folder, after } = wanted;
        let which = (harness, account, session);
        let kept = lock(&self.open)
            .take()
            .filter(|open| after > 0 && open.which == which && open.read_at.elapsed() < KEPT)
            .map(|open| open.entries);
        let entries = match kept {
            Some(entries) => entries,
            None => Arc::new(self.read_all(&which, Path::new(&folder)).await?),
        };
        let (has_folder, repository) = self.repository(Path::new(&folder)).await;
        let (said, more) = part(&entries, after);
        if more {
            *lock(&self.open) = Some(OpenChat { which, entries, read_at: Instant::now() });
        }
        Ok(ChatPart { said, has_folder, repository, more })
    }

    async fn read_all(
        &self,
        (harness, account, session): &(String, Account, String),
        folder: &Path,
    ) -> Result<Vec<ChatEntry>> {
        let _place = self.places.acquire().await.map_err(Error::internal)?;
        let said = self.archive(harness, *account).await?.read(session, folder).await?;
        Ok(said.into_iter().map(entry).collect())
    }

    async fn archive(&self, harness: &str, account: Account) -> Result<Archive> {
        let harness = self.tools.harness(harness, account).await?;
        // The same one as for questions, because harnesses keep notes about every folder they were in.
        let folder = self.tools.setup.home.join("questions");
        fs::create_dir_all(&folder).await?;
        Archive::open(&harness, &folder).await
    }

    /// The hub knows what happened in its own folders, and questions aren't chats.
    async fn is_own(&self, folder: &Path) -> bool {
        let home = &self.tools.setup.home;
        folder.starts_with(home) || fs::canonicalize(home).await.is_ok_and(|home| folder.starts_with(home))
    }

    async fn described(
        &self,
        SavedConversation { session, folder, title, changed_at_ms }: SavedConversation,
        folders: &mut HashMap<PathBuf, Found>,
    ) -> ChatOnMachine {
        let known = folders.get(&folder).cloned();
        let (has_folder, repository) = if let Some(known) = known {
            known
        } else {
            let found = self.repository(&folder).await;
            folders.insert(folder.clone(), found.clone());
            found
        };
        let folder = folder.to_string_lossy().into_owned();
        ChatOnMachine { session, folder, title, changed_at_ms, has_folder, repository }
    }

    /// A folder that can't be read doesn't hide its chat.
    async fn repository(&self, folder: &Path) -> Found {
        let Ok(real) = fs::canonicalize(folder).await else { return (false, None) };
        let home = self.tools.systems.home(&real).await.unwrap_or_else(|error| {
            tracing::info!("the repository of a saved chat can't be read: {error}");
            None
        });
        let repository = home.map(|home| ChatRepository {
            is_top: home.top == real,
            folder: home.repository.to_string_lossy().into_owned(),
            url: home.address,
            line: home.line,
            is_main_line: home.is_main_line,
        });
        (true, repository)
    }
}

fn entry(said: Said) -> ChatEntry {
    let entry = match said {
        Said::Message(text) => ChatEntry::User { text },
        Said::Entry { kind, content } => ChatEntry::Agent { kind: kind.as_str().into(), content },
    };
    if length(&entry) <= LARGEST { entry } else { shortened(entry) }
}

fn length(entry: &ChatEntry) -> usize {
    serde_json::to_string(entry).map_or(0, |text| text.len())
}

fn shortened(entry: ChatEntry) -> ChatEntry {
    match entry {
        ChatEntry::User { text } => {
            let begin: String = text.chars().take(LARGEST / 8).collect();
            ChatEntry::User { text: format!("{begin}\n\n[{TOO_LARGE}]") }
        }
        ChatEntry::Agent { kind, content } => {
            let kept = ["toolCallId", "title", "kind", "status"];
            let kept =
                kept.into_iter().filter_map(|name| Some((name.to_owned(), content.get(name)?.clone())));
            let mut short: serde_json::Map<String, Value> =
                kept.filter(|(_, value)| value.to_string().len() < 1024).collect();
            let field = if content.get("toolCallId").is_some() { "rawOutput" } else { "text" };
            short.insert(field.into(), json!(TOO_LARGE));
            ChatEntry::Agent { kind, content: short.into() }
        }
    }
}

/// At least one, if there is any left.
fn part(entries: &[ChatEntry], after: usize) -> (Vec<ChatEntry>, bool) {
    let (mut said, mut size) = (Vec::new(), 0);
    for entry in entries.iter().skip(after) {
        size += length(entry);
        if !said.is_empty() && size > LARGEST {
            return (said, true);
        }
        said.push(entry.clone());
    }
    (said, false)
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::ItemKind;

    use super::*;

    #[test]
    fn a_long_chat_comes_in_parts_that_fit() {
        let entry = |letter: &str| ChatEntry::User { text: letter.repeat(LARGEST / 2 - 100) };
        let all = [entry("a"), entry("b"), entry("c")];
        assert_eq!(part(&all, 0), (all[..2].to_vec(), true));
        assert_eq!(part(&all, 2), (all[2..].to_vec(), false));
        assert_eq!(part(&all, 9), (Vec::new(), false));
    }

    #[test]
    fn what_never_fits_says_so() {
        let much = "x".repeat(LARGEST);
        let content = json!({ "toolCallId": "1", "title": "Read", "status": "completed", "rawOutput": much });
        let short = entry(Said::Entry { kind: ItemKind::ToolCall, content });
        let expected =
            json!({ "toolCallId": "1", "title": "Read", "status": "completed", "rawOutput": TOO_LARGE });
        assert_eq!(short, ChatEntry::Agent { kind: "tool_call".into(), content: expected });
        let ChatEntry::User { text } = entry(Said::Message(much)) else { panic!("not a message") };
        assert!(text.len() < LARGEST && text.ends_with(&format!("[{TOO_LARGE}]")));
    }
}
