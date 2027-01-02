use std::fmt;

use huxflux_kernel::{ArtifactKeyId, Error, FileHash, MachineId, Result};
use serde::Serialize;
use utoipa::ToSchema;

use crate::files_pictures::Pixels;

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// For one file, in bytes.
    pub max_file: u64,
    /// For everything together, with uploads that aren't finished.
    pub max_total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_file: 256 * MIB, max_total: 20 * 1024 * MIB }
    }
}

/// Who uploads or reads a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    User,
    /// The user's agents in other systems. What only the user has sent stays unknown to them.
    AgentsElsewhere,
    /// Another system with a key of its own. What anyone else has sent stays unknown to it.
    System {
        key: ArtifactKeyId,
        is_agent: bool,
    },
    Machine(MachineId),
}

impl fmt::Display for Who {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User => f.write_str("user"),
            Self::AgentsElsewhere => f.write_str("agents-elsewhere"),
            Self::System { key, is_agent: false } => key.fmt(f),
            Self::System { key, is_agent: true } => write!(f, "{key}-agents"),
            Self::Machine(id) => id.fmt(f),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub hash: FileHash,
    pub size: u64,
    /// Set only for images that are safe to show.
    pub media_type: Option<String>,
    pub pixels: Option<Pixels>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Upload {
    pub hash: FileHash,
    pub size: u64,
    /// The next part starts at this byte.
    pub received: u64,
    /// The file is complete, so there is nothing left to send.
    pub present: bool,
}

/// Where a part belongs in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) start: u64,
    pub(crate) total: u64,
}

/// Reads a `Content-Range`, such as `bytes 0-99/250`. Without one, the content is the whole file.
pub(crate) fn place(range: Option<&str>, length: u64) -> Result<Place> {
    let Some(range) = range else { return Ok(Place { start: 0, total: length }) };
    let read = || {
        let (bytes, total) = range.strip_prefix("bytes ")?.split_once('/')?;
        let (start, last) = bytes.split_once('-')?;
        let (start, last, total): (u64, u64, u64) =
            (start.parse().ok()?, last.parse().ok()?, total.parse().ok()?);
        let end = last.checked_add(1)?;
        (end.checked_sub(start)? == length && end <= total).then_some(Place { start, total })
    };
    read().ok_or_else(|| {
        let text = "Send a Content-Range that fits the content, such as \"bytes 0-99/250\".";
        Error::invalid("invalid_range", text)
    })
}

/// The type of an image that a browser can show without running anything. SVG can contain scripts.
pub(crate) fn image_type(start: &[u8]) -> Option<&'static str> {
    match start {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// One that apps and browsers can show.
pub fn is_picture(content: &[u8]) -> bool {
    image_type(content).is_some()
}

/// To save it under this name, instead of showing it.
pub fn attachment(name: &str) -> String {
    disposition(false, Some(name))
}

/// The form of RFC 6266, in which any name is plain text.
pub(crate) fn disposition(is_image: bool, name: Option<&str>) -> String {
    let mut text = String::from(if is_image { "inline" } else { "attachment" });
    if let Some(name) = name {
        text.push_str("; filename*=UTF-8''");
        text.extend(name.bytes().map(|byte| match byte {
            b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
            _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        }));
    }
    text
}

pub(crate) fn file_not_found() -> Error {
    Error::not_found("file_not_found", "This file isn't here. Upload it first.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_must_fit_its_range() {
        assert_eq!(place(None, 5).ok(), Some(Place { start: 0, total: 5 }));
        assert_eq!(place(Some("bytes 2-4/9"), 3).ok(), Some(Place { start: 2, total: 9 }));
        let max = u64::MAX;
        for wrong in ["2-4/9", "bytes 2-4/*", "bytes 4-2/9", "bytes 2-5/9", "bytes 2-4/4", "bytes */9", ""] {
            assert!(place(Some(wrong), 3).is_err(), "{wrong}");
        }
        assert!(place(Some(&format!("bytes 0-{max}/{max}")), 0).is_err());
    }

    #[test]
    fn only_harmless_images_have_a_type() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\nmore"), Some("image/png"));
        assert_eq!(image_type(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(image_type(b"GIF89a"), Some("image/gif"));
        assert_eq!(image_type(b"RIFF1234WEBPVP8 "), Some("image/webp"));
        for other in [&b"<svg onload='x()'>"[..], b"<html>", b"RIFF1234WAVE", b"%PDF-1.7", b""] {
            assert_eq!(image_type(other), None);
        }
    }

    #[test]
    fn a_name_can_not_add_headers() {
        let text = disposition(false, Some("a b\"\r\nX: é.txt"));
        assert_eq!(text, "attachment; filename*=UTF-8''a%20b%22%0D%0AX%3A%20%C3%A9.txt");
        assert_eq!(disposition(true, None), "inline");
    }
}
