//! What has to be on the disk so that Chrome finds the runner: a note for Chrome, the program it may start, and the
//! extension itself.

use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use serde_json::json;
use tokio::fs;

use crate::ChromePlace;

/// Chrome computes it from the `key` in the manifest. Only this extension may start the program.
const EXTENSION: &str = "bkajgpkcfcejncaannaadflphlmfihkk";
/// Chrome finds the program by this name.
const NAME: &str = "com.huxflux.chrome";

/// Where Chrome and Chromium keep what belongs to a user, in their home folder.
const DATA: [&str; 4] = [
    ".config/google-chrome",
    ".config/chromium",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
];

const FILES: [(&str, &str); 8] = [
    ("manifest.json", include_str!("../extension/manifest.json")),
    ("background.js", include_str!("../extension/background.js")),
    ("workers.js", include_str!("../extension/workers.js")),
    ("page.js", include_str!("../extension/page.js")),
    ("look.js", include_str!("../extension/look.js")),
    ("keys.js", include_str!("../extension/keys.js")),
    ("popup.html", include_str!("../extension/popup.html")),
    ("popup.js", include_str!("../extension/popup.js")),
];

fn program(place: &ChromePlace) -> PathBuf {
    place.folder.join("host")
}

pub(crate) fn extension(place: &ChromePlace) -> PathBuf {
    place.folder.join("extension")
}

fn note(data: &Path) -> PathBuf {
    data.join("NativeMessagingHosts").join(format!("{NAME}.json"))
}

/// Other users of this machine must not reach anything in there.
pub(crate) async fn prepare(place: &ChromePlace) -> io::Result<()> {
    let mut folder = fs::DirBuilder::new();
    #[cfg(unix)]
    folder.mode(0o700);
    missing_is_fine(folder.create(&place.folder).await, ErrorKind::AlreadyExists)?;
    let extension = extension(place);
    fs::create_dir_all(&extension).await?;
    for (name, text) in FILES {
        fs::write(extension.join(name), text).await?;
    }
    missing_is_fine(fs::remove_file(program(place)).await, ErrorKind::NotFound)?;
    #[cfg(unix)]
    fs::symlink(&place.program, program(place)).await?;
    Ok(())
}

/// Tells each Chrome of the user which program belongs to the extension.
pub(crate) async fn announce(place: &ChromePlace) -> Result<()> {
    let text = json!({
        "name": NAME,
        "description": "Connects Chrome with Huxflux on this computer",
        "path": program(place),
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION}/")],
    });
    let mut found = false;
    for data in DATA.map(|data| place.user_home.join(data)) {
        if !fs::try_exists(&data).await? {
            continue;
        }
        let note = note(&data);
        if let Some(folder) = note.parent() {
            fs::create_dir_all(folder).await?;
        }
        fs::write(note, text.to_string()).await?;
        found = true;
    }
    if found {
        return Ok(());
    }
    let why = "Chrome was never used on this machine. Open it there once, and then try again.";
    Err(Error::conflict("chrome_missing", why))
}

pub(crate) async fn withdraw(place: &ChromePlace) -> io::Result<()> {
    for data in DATA.map(|data| place.user_home.join(data)) {
        missing_is_fine(fs::remove_file(note(&data)).await, ErrorKind::NotFound)?;
    }
    Ok(())
}

/// For when Huxflux leaves this computer with its data in `home`. Notes of another installation stay.
pub async fn forget_computer(user_home: &Path, home: &Path) -> io::Result<()> {
    for note in DATA.map(|data| note(&user_home.join(data))) {
        let Ok(text) = fs::read(&note).await else { continue };
        let named = serde_json::from_slice::<serde_json::Value>(&text).ok();
        let program = named.as_ref().and_then(|note| note.get("path")?.as_str());
        if program.is_some_and(|program| Path::new(program).starts_with(home)) {
            missing_is_fine(fs::remove_file(&note).await, ErrorKind::NotFound)?;
        }
    }
    Ok(())
}

fn key(place: &ChromePlace) -> PathBuf {
    place.folder.join("key")
}

pub(crate) async fn saved_key(place: &ChromePlace) -> io::Result<Option<String>> {
    match fs::read_to_string(key(place)).await {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        text => text.map(Some),
    }
}

/// `None` removes it. The folder is closed for others, and so is the file.
pub(crate) async fn save_key(place: &ChromePlace, text: Option<&str>) -> io::Result<()> {
    let path = key(place);
    missing_is_fine(fs::remove_file(&path).await, ErrorKind::NotFound)?;
    let Some(text) = text else { return Ok(()) };
    let mut file = fs::OpenOptions::new();
    #[cfg(unix)]
    file.mode(0o600);
    let mut file = file.write(true).create_new(true).open(path).await?;
    tokio::io::AsyncWriteExt::write_all(&mut file, text.as_bytes()).await?;
    file.sync_all().await
}

fn missing_is_fine(result: io::Result<()>, kind: ErrorKind) -> io::Result<()> {
    match result {
        Err(error) if error.kind() != kind => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::digest::{SHA256, digest};
    use base64::{Engine, prelude::BASE64_STANDARD};

    use super::*;

    #[test]
    fn the_extension_asks_for_little_and_has_the_expected_name() {
        let (_, manifest) = FILES[0];
        let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
        assert_eq!(manifest["permissions"], json!(["debugger", "nativeMessaging", "storage"]));
        for more in
            ["host_permissions", "optional_permissions", "content_scripts", "web_accessible_resources"]
        {
            assert!(manifest.get(more).is_none(), "{more}");
        }
        assert_eq!(manifest["externally_connectable"], json!({ "ids": [], "matches": [] }));
        assert_eq!(manifest["incognito"], "not_allowed");

        // As Chrome does it: the start of the hash, with letters for its digits.
        let key = BASE64_STANDARD.decode(manifest["key"].as_str().unwrap()).unwrap();
        let hash = digest(&SHA256, &key);
        let letters = hash.as_ref().iter().take(16).flat_map(|byte| [byte >> 4, byte & 15]);
        let id: String = letters.map(|digit| char::from(b'a' + digit)).collect();
        assert_eq!(id, EXTENSION);
    }
}
