//! Writes the example data, with the same result each time.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

use serde_json::{Value, json};

use crate::{example_captures::Capture, example_story::Story};

/// Where the example is in the data, instead of a temporary folder.
const FOLDER: &str = "/example";
const ID_DIGITS: usize = 32;
const HOUR_MS: i64 = 3_600_000;
/// What the names of lines start with.
const LINE: &str = "\"huxflux/";

/// The story is before this time, and the computer that records it is after it.
pub(crate) struct Recording {
    pub(crate) folder: String,
    pub(crate) recorded_after_ms: i64,
    pub(crate) story_ends_ms: i64,
}

/// Apps that show the example don't run on the computer that recorded it.
const NO_COMPUTER: &str = "example:0000000000000000000000000000000000000000000000000000000000000000";

impl Recording {
    pub(crate) fn write(&self, story: &Story<'_>, to: &Path) -> anyhow::Result<()> {
        let mut files = BTreeMap::new();
        for Capture { file, answer, .. } in &story.captures.0 {
            files.insert(file.clone(), self.fixed(answer.clone()));
        }
        files.insert("index.json".into(), story.captures.index());
        files.insert("steps.json".into(), json!(story.settled));
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        for (file, content) in files {
            let text = match file.as_str() {
                // One line for each, which nobody reads.
                "steps.json" => content.to_string().replace("],[", "],\n["),
                _ => serde_json::to_string_pretty(&content)?,
            };
            texts.insert(file, format!("{text}\n"));
        }
        let mut events = String::new();
        let (after, last) = story.recorded;
        for frame in story.heard.frames().iter().filter(|one| one.id > Some(after) && one.id <= Some(last)) {
            let data = self.fixed(frame.data.clone());
            let id = frame.id.unwrap_or_default();
            write!(events, "id: {id}\nevent: {}\ndata: {data}\n\n", frame.kind)?;
        }
        texts.insert("events.sse".into(), events);
        let ids = numbered(texts.values());
        let projects = lines_of_projects(&texts, &ids);
        remove_old(to, &texts)?;
        for (file, text) in texts {
            let path = to.join(file);
            fs::create_dir_all(path.parent().unwrap_or(to))?;
            fs::write(path, with_lines(&with_ids(&text, &ids), &projects).replace(&self.folder, FOLDER))?;
        }
        Ok(())
    }

    /// Times from the real clock become the end of the story.
    fn fixed(&self, value: Value) -> Value {
        match value {
            Value::Object(fields) => {
                let fields = fields.into_iter().map(|(name, value)| {
                    let is_real = name.ends_with("_ms") && value.as_i64() >= Some(self.recorded_after_ms);
                    let is_far = value.as_i64() >= Some(self.recorded_after_ms + 86_400_000_000);
                    // What lies ahead, such as when a limit resets, stays as many hours away.
                    let ahead_ms = value.as_i64().unwrap_or_default() - self.recorded_after_ms;
                    let ahead_ms = (ahead_ms + HOUR_MS / 2).div_euclid(HOUR_MS) * HOUR_MS;
                    let value = if name == "computer" {
                        NO_COMPUTER.into()
                    } else if is_real && !is_far {
                        (self.story_ends_ms + ahead_ms).into()
                    } else {
                        self.fixed(value)
                    };
                    (name, value)
                });
                Value::Object(fields.collect())
            }
            Value::Array(all) => all.into_iter().map(|one| self.fixed(one)).collect(),
            other => other,
        }
    }
}

/// Files of the last recording that there are no more.
fn remove_old(from: &Path, now: &BTreeMap<String, String>) -> anyhow::Result<()> {
    let Ok(index) = fs::read(from.join("index.json")) else { return Ok(()) };
    let index: Vec<BTreeMap<String, String>> = serde_json::from_slice(&index)?;
    for file in index.iter().filter_map(|one| one.get("file")).filter(|file| !now.contains_key(*file)) {
        fs::remove_file(from.join(file))?;
    }
    Ok(())
}

/// The digits of an ID that start here, if there is one, such as in `agt_…`.
fn id_at(text: &str, at: usize) -> Option<&str> {
    let digits = text.get(at + 1..=at + ID_DIGITS)?;
    let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    (digits.bytes().all(is_hex) && !text[at + 1 + ID_DIGITS..].bytes().next().is_some_and(is_hex))
        .then_some(digits)
}

/// IDs sort by time, so they get numbers in that order.
fn numbered<'a>(texts: impl Iterator<Item = &'a String>) -> BTreeMap<String, String> {
    let mut ids = BTreeSet::new();
    for text in texts {
        ids.extend(text.match_indices('_').filter_map(|(at, _)| id_at(text, at)));
    }
    let number = |(number, id): (usize, &str)| (id.to_owned(), format!("{:0ID_DIGITS$x}", number + 1));
    ids.into_iter().enumerate().map(number).collect()
}

fn with_ids(text: &str, ids: &BTreeMap<String, String>) -> String {
    let (mut fixed, mut done) = (String::with_capacity(text.len()), 0);
    for (at, _) in text.match_indices('_') {
        if let Some(id) = id_at(text, at).and_then(|id| ids.get(id)) {
            fixed.push_str(&text[done..=at]);
            fixed.push_str(id);
            done = at + 1 + ID_DIGITS;
        }
    }
    fixed.push_str(&text[done..]);
    fixed
}

/// The name of a project's line ends with the last digits of its ID. Returns those ends, and what comes instead.
fn lines_of_projects(texts: &BTreeMap<String, String>, ids: &BTreeMap<String, String>) -> Vec<[String; 2]> {
    let ids_in = |text: &str| -> Vec<String> {
        text.match_indices("prj_").filter_map(|(at, _)| id_at(text, at + 3)).map(ToOwned::to_owned).collect()
    };
    let end = |id: &str| format!("-{}\"", &id[ID_DIGITS - 4..]);
    let projects: BTreeSet<_> = texts.values().flat_map(|text| ids_in(text)).collect();
    projects.iter().filter_map(|id| Some([end(id), end(ids.get(id)?)])).collect()
}

fn with_lines(text: &str, projects: &[[String; 2]]) -> String {
    let lines = text.split(LINE).map(|rest| {
        let (line, after) = rest.split_at(rest.find('"').map_or(0, |at| at + 1));
        let known = projects.iter().find_map(|[end, new]| Some((line.strip_suffix(end)?, new)));
        known.map_or_else(|| rest.to_owned(), |(line, new)| format!("{line}{new}{after}"))
    });
    lines.collect::<Vec<_>>().join(LINE)
}
