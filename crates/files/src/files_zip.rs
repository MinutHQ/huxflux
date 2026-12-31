//! Several files as one download that every computer can open.

use std::io;

use axum::body::{Body, Bytes};
use futures_util::stream::poll_fn;
use huxflux_kernel::{Error, FileHash, Result};
use tokio::{fs::File, io::AsyncReadExt, sync::mpsc};

use crate::Files;

const PART: usize = 64 * 1024;
/// More needs another format.
const MOST_BYTES: u64 = u32::MAX as u64;
const MOST_FILES: usize = u16::MAX as usize - 1;
/// A place in the list at the end, without its name.
const LISTED: u64 = 46;
const HEAD: u64 = 30;
const END: u64 = 22;
/// The first day that the format knows, so that the same files always make the same download.
const DAY: u16 = 0x21;
const NAMES_ARE_UTF8: u16 = 0x800;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    pub path: String,
    pub hash: FileHash,
    pub size: u64,
}

impl Files {
    /// The content of a `.zip` with these files, and its length. The caller has checked who asks.
    ///
    /// The files aren't made smaller, so most of the work is reading them.
    pub fn zip(&self, entries: Vec<ZipEntry>) -> Result<(Body, u64)> {
        let length = length(&entries);
        if length > MOST_BYTES || entries.len() > MOST_FILES {
            return Err(Error::invalid("too_large", "This is too large for one download."));
        }
        let (send, mut receive) = mpsc::channel(4);
        let files = self.clone();
        // It ends with the download, because then nobody receives anymore.
        tokio::spawn(async move {
            if let Err(error) = write(&files, &entries, &send).await {
                send.send(Err(error)).await.ok();
            }
        });
        Ok((Body::from_stream(poll_fn(move |context| receive.poll_recv(context))), length))
    }
}

fn length(entries: &[ZipEntry]) -> u64 {
    let each = |entry: &ZipEntry| HEAD + LISTED + 2 * entry.path.len() as u64 + entry.size;
    entries.iter().map(each).sum::<u64>() + END
}

type Sender = mpsc::Sender<io::Result<Bytes>>;

async fn write(files: &Files, entries: &[ZipEntry], send: &Sender) -> io::Result<()> {
    let (mut list, mut at) = (Vec::new(), 0);
    for entry in entries {
        let sum = read(files, entry, None).await?;
        let shared = shared(entry, sum)?;
        let head = [b"PK\x03\x04", &shared[..], entry.path.as_bytes()].concat();
        list.extend(listed(&shared, &entry.path, at));
        at += u32::try_from(head.len()).map_err(io::Error::other)?;
        at += u32::try_from(entry.size).map_err(io::Error::other)?;
        pass(send, head).await?;
        if read(files, entry, Some(send)).await? != sum {
            return Err(io::Error::other("a file changed while it was read"));
        }
    }
    let end = end(entries.len(), list.len(), at)?;
    list.extend(end);
    pass(send, list).await
}

async fn pass(send: &Sender, content: Vec<u8>) -> io::Result<()> {
    send.send(Ok(content.into())).await.map_err(|_| io::ErrorKind::BrokenPipe.into())
}

/// Returns its checksum, which has to come before the content.
async fn read(files: &Files, entry: &ZipEntry, send: Option<&Sender>) -> io::Result<u32> {
    let mut file = File::open(files.path(entry.hash)).await?;
    let (mut sum, mut size) = (crc32fast::Hasher::new(), 0);
    loop {
        let mut part = Vec::with_capacity(PART);
        if (&mut file).take(PART as u64).read_to_end(&mut part).await? == 0 {
            break;
        }
        sum.update(&part);
        size += part.len() as u64;
        if let Some(send) = send {
            pass(send, part).await?;
        }
    }
    if size != entry.size {
        return Err(io::Error::other("a file has another size than expected"));
    }
    Ok(sum.finalize())
}

/// What is the same before the content and in the list at the end.
fn shared(entry: &ZipEntry, sum: u32) -> io::Result<Vec<u8>> {
    let size = u32::try_from(entry.size).map_err(io::Error::other)?;
    let name = u16::try_from(entry.path.len()).map_err(io::Error::other)?;
    let mut bytes = Vec::with_capacity(26);
    // The version of the format, how names are written, not made smaller, and midnight.
    for value in [10, NAMES_ARE_UTF8, 0, 0, DAY] {
        bytes.extend(value.to_le_bytes());
    }
    for value in [sum, size, size] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(name.to_le_bytes());
    bytes.extend([0; 2]);
    Ok(bytes)
}

fn listed(shared: &[u8], path: &str, at: u32) -> Vec<u8> {
    // Made on Unix, so that the permissions behind it count.
    let mut bytes = [b"PK\x01\x02\x0a\x03", shared].concat();
    // No comment, the first disk, and nothing special inside.
    bytes.extend([0; 6]);
    bytes.extend((0o100_644_u32 << 16).to_le_bytes());
    bytes.extend(at.to_le_bytes());
    bytes.extend(path.as_bytes());
    bytes
}

fn end(files: usize, length: usize, at: u32) -> io::Result<Vec<u8>> {
    let files = u16::try_from(files).map_err(io::Error::other)?.to_le_bytes();
    let length = u32::try_from(length).map_err(io::Error::other)?.to_le_bytes();
    Ok([b"PK\x05\x06\0\0\0\0", &files[..], &files, &length, &at.to_le_bytes(), &[0; 2]].concat())
}
