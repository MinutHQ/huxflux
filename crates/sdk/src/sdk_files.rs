//! Files to and from the hub. Both go on where they were after a lost connection, and after a restart of the app.

use std::{
    io::SeekFrom,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use huxflux_kernel::{FileHash, FileHasher};
use hyper::{
    Method, StatusCode,
    header::{CONTENT_RANGE, CONTENT_TYPE, RANGE},
};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    fs::{self, File, OpenOptions},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::watch,
    time::sleep,
};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    sdk_http::next_piece,
    sdk_problem::{Failure, Problem, Result},
    sdk_timing::Timing,
    sdk_ways::{Ask, Ways},
    sdk_work::{Threads, Work},
};

const PIECE: usize = 64 * 1024;
/// A file that changes while it is sent, or a disk of the hub that is broken, never gets there.
const MOST_ERRORS: u32 = 10;

/// A file on its way. It tries again until it is done, refused or dropped.
pub struct Transfer {
    progress: Arc<Progress>,
    done: watch::Receiver<Option<Result<String>>>,
    _working: AbortOnDropHandle<()>,
    work: Work,
    _threads: Arc<Threads>,
}

#[derive(Debug, Default)]
struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

#[derive(Deserialize)]
struct Uploads {
    files: Vec<Upload>,
    max_part: u64,
}

#[derive(Deserialize)]
struct Upload {
    received: u64,
    present: bool,
}

/// What a transfer needs of its hub.
#[derive(Clone)]
pub(crate) struct Carrier {
    pub(crate) ways: Arc<Ways>,
    pub(crate) work: Work,
    pub(crate) threads: Arc<Threads>,
    pub(crate) timing: Timing,
}

impl Transfer {
    /// In bytes.
    pub fn done(&self) -> u64 {
        self.progress.done.load(Ordering::Relaxed)
    }

    /// 0 until it is known.
    pub fn total(&self) -> u64 {
        self.progress.total.load(Ordering::Relaxed)
    }

    /// The SHA-256 of the file, which is its name in messages.
    pub async fn finish(&self) -> Result<String> {
        let mut done = self.done.clone();
        self.work
            .run(async move {
                let result = done.wait_for(Option::is_some).await.map(|result| result.clone());
                result.ok().flatten().unwrap_or_else(|| Err(Problem::internal("a file stopped on its way")))
            })
            .await
    }
}

impl Carrier {
    fn start<F: Future<Output = Result<String>> + Send + 'static>(
        &self,
        carry: impl FnOnce(Self, Arc<Progress>) -> F,
    ) -> Transfer {
        let progress = Arc::new(Progress::default());
        let (sender, done) = watch::channel(None);
        let (carried, work) = (carry(self.clone(), Arc::clone(&progress)), self.work.clone());
        let working = self.work.start(async move { drop(sender.send(Some(work.run(carried).await))) });
        Transfer {
            progress,
            done,
            _working: working,
            work: self.work.clone(),
            _threads: Arc::clone(&self.threads),
        }
    }

    pub(crate) fn upload(&self, file: PathBuf) -> Transfer {
        self.start(|this, progress| async move { this.carry_up(&file, &progress).await })
    }

    /// Asks the same again until there is an answer.
    async fn insist<T, F: Future<Output = Result<T, Failure>>>(&self, ask: impl Fn() -> F) -> Result<T> {
        let (mut failures, mut errors) = (0, 0);
        loop {
            self.ways.opened().await;
            let failure = match ask().await {
                Ok(answer) => return Ok(answer),
                Err(failure) => failure,
            };
            errors += u32::from(matches!(&failure, Failure::Refused(..)));
            if !failure.can_pass() || errors > MOST_ERRORS {
                return Err(failure.into());
            }
            sleep(self.timing.wait_after(failures)).await;
            failures += 1;
        }
    }

    async fn carry_up(self, path: &Path, progress: &Progress) -> Result<String> {
        let (hash, size) = hash_of(path, u64::MAX).await?;
        let hash = hash.finish().to_string();
        progress.total.store(size, Ordering::Relaxed);
        let mut file = File::open(path).await.map_err(Problem::storage)?;
        let (mut failures, mut errors) = (0, 0);
        loop {
            let new = json!({ "files": [{ "hash": hash, "size": size }] });
            let started = self.insist(|| self.ways.ask(Ask::json(Method::POST, "/v1/uploads", &new))).await?;
            let Ok(Uploads { files, max_part }) = serde_json::from_slice(&started) else {
                return Err(unclear());
            };
            let Some(Upload { mut received, mut present }) = files.into_iter().next() else {
                return Err(unclear());
            };
            let failure = loop {
                progress.done.store(received, Ordering::Relaxed);
                if present {
                    return Ok(hash);
                }
                let part =
                    read_part(&mut file, received, max_part.min(size.saturating_sub(received))).await?;
                match self.send_part(&hash, (received, size), part).await {
                    Ok(upload) => {
                        failures = 0;
                        // Otherwise it would send the same part forever.
                        if !upload.present && upload.received <= received {
                            break unclear_failure();
                        }
                        (received, present) = (upload.received, upload.present);
                    }
                    Err(failure) => break failure,
                }
            };
            // A conflict means that another part has arrived meanwhile, perhaps the same one.
            let is_conflict = matches!(&failure, Failure::Refused(StatusCode::CONFLICT, _));
            errors += u32::from(matches!(&failure, Failure::Refused(..)));
            if !(failure.can_pass() || is_conflict) || errors > MOST_ERRORS {
                return Err(failure.into());
            }
            sleep(self.timing.wait_after(failures)).await;
            failures += 1;
        }
    }

    async fn send_part(
        &self,
        hash: &str,
        (from, size): (u64, u64),
        part: Vec<u8>,
    ) -> Result<Upload, Failure> {
        let mut ask = Ask::get(format!("/v1/uploads/{hash}"));
        if size > 0 {
            let range = format!("bytes {from}-{}/{size}", from + part.len() as u64 - 1);
            ask = ask.with(CONTENT_RANGE, &range).map_err(Failure::NoAnswer)?;
        }
        ask = ask.with(CONTENT_TYPE, "application/octet-stream").map_err(Failure::NoAnswer)?;
        (ask.method, ask.body) = (Method::PUT, part.into());
        let answer = self.ways.ask(ask).await?;
        serde_json::from_slice(&answer).map_err(|_| unclear_failure())
    }

    /// What has arrived waits next to `to` until it is complete.
    pub(crate) fn download(&self, hash: FileHash, to: PathBuf) -> Transfer {
        self.start(|this, progress| async move { this.carry_down(hash, &to, &progress).await })
    }

    async fn carry_down(self, hash: FileHash, to: &Path, progress: &Progress) -> Result<String> {
        let mut name = to.file_name().unwrap_or_default().to_owned();
        name.push(".part");
        let part = to.with_file_name(name);
        let (mut failures, mut errors) = (0, 0);
        loop {
            self.ways.opened().await;
            let before = progress.done.load(Ordering::Relaxed);
            let failure = match self.fetch(&hash, &part, progress).await? {
                Ok(true) => {
                    fs::rename(&part, to).await.map_err(Problem::storage)?;
                    return Ok(hash.to_string());
                }
                // It isn't what was asked for, so it starts again.
                Ok(false) => {
                    fs::remove_file(&part).await.map_err(Problem::storage)?;
                    unclear_failure()
                }
                Err(failure) => failure,
            };
            errors += u32::from(matches!(&failure, Failure::Refused(..)));
            if !failure.can_pass() || errors > MOST_ERRORS {
                return Err(failure.into());
            }
            failures = if progress.done.load(Ordering::Relaxed) > before { 0 } else { failures + 1 };
            sleep(self.timing.wait_after(failures)).await;
        }
    }

    /// Returns whether the whole file is there and right. The outer error is about this device.
    async fn fetch(
        &self,
        hash: &FileHash,
        part: &Path,
        progress: &Progress,
    ) -> Result<Result<bool, Failure>> {
        let has = fs::metadata(part).await.map_or(0, |about| about.len());
        let mut ask = Ask::get(format!("/v1/files/{hash}"));
        if has > 0 {
            ask = ask.with(RANGE, &format!("bytes={has}-"))?;
        }
        let response = match self.ways.start(ask).await {
            Ok(response) => response,
            // There is nothing after what is here already.
            Err(Failure::Refused(StatusCode::RANGE_NOT_SATISFIABLE, _)) => {
                return Ok(Ok(hash_of(part, u64::MAX).await?.0.finish() == *hash));
            }
            Err(failure) => return Ok(Err(failure)),
        };
        let goes_on = response.status() == StatusCode::PARTIAL_CONTENT;
        let (mut hasher, mut has) =
            if goes_on { hash_of(part, has).await? } else { (FileHasher::default(), 0) };
        let length = response.headers().get(hyper::header::CONTENT_LENGTH);
        let length = length.and_then(|length| length.to_str().ok()?.parse::<u64>().ok());
        progress.total.store(length.map_or(0, |length| has + length), Ordering::Relaxed);
        progress.done.store(has, Ordering::Relaxed);
        if let Some(folder) = part.parent() {
            fs::create_dir_all(folder).await.map_err(Problem::storage)?;
        }
        let mut open = OpenOptions::new();
        open.create(true).append(goes_on).write(true).truncate(!goes_on);
        let mut file = open.open(part).await.map_err(Problem::storage)?;
        let mut body = response.into_body();
        loop {
            let piece = match next_piece(&mut body, self.timing.silence).await {
                Ok(Some(piece)) => piece,
                Ok(None) => break,
                Err(failure) => {
                    file.flush().await.map_err(Problem::storage)?;
                    return Ok(Err(failure));
                }
            };
            file.write_all(&piece).await.map_err(Problem::storage)?;
            hasher.update(&piece);
            has += piece.len() as u64;
            progress.done.store(has, Ordering::Relaxed);
        }
        file.sync_all().await.map_err(Problem::storage)?;
        Ok(Ok(hasher.finish() == *hash))
    }
}

fn unclear() -> Problem {
    Problem::new("unclear_answer", "The hub answered something else than expected.")
}

/// It is tried again, but not forever.
fn unclear_failure() -> Failure {
    Failure::Refused(StatusCode::BAD_GATEWAY, unclear())
}

async fn read_part(file: &mut File, from: u64, length: u64) -> Result<Vec<u8>> {
    let mut part = vec![0; usize::try_from(length).map_err(Problem::internal)?];
    file.seek(SeekFrom::Start(from)).await.map_err(Problem::storage)?;
    file.read_exact(&mut part).await.map_err(Problem::storage)?;
    Ok(part)
}

/// Of the first `length` bytes at most, and how many there are.
async fn hash_of(path: &Path, length: u64) -> Result<(FileHasher, u64)> {
    let mut file = File::open(path).await.map_err(Problem::storage)?.take(length);
    let (mut hasher, mut size, mut piece) = (FileHasher::default(), 0, vec![0; PIECE]);
    loop {
        let count = file.read(&mut piece).await.map_err(Problem::storage)?;
        if count == 0 {
            return Ok((hasher, size));
        }
        hasher.update(piece.get(..count).unwrap_or_default());
        size += count as u64;
    }
}
