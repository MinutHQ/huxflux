//! The way to what runs on a machine, through the connection that the machine has to the hub.

use std::{
    future::pending,
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{MachineId, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_protocol::{
    CLOSE_STREAM, CONNECT_SERVER, ConnectServer, FIND_SERVER, FindServer, FoundServer, LARGEST_PART,
    LIST_PROCESSES, ListProcesses, READ_STREAM, READ_WAIT_MS, RunningProcess, SHOW_PLACE, ServerStream,
    ShownPlace, StreamPart, WRITE_STREAM, WriteStream,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf, duplex, split},
    select,
};
use tokio_util::sync::{CancellationToken, DropGuard};

/// For what a machine answers at once.
const PATIENCE: Duration = Duration::from_secs(15);
const READ_PATIENCE: Duration = Duration::from_millis(READ_WAIT_MS + 15_000);
/// A server that takes nothing for so long hangs.
const WRITE_PATIENCE: Duration = Duration::from_mins(2);

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// Where servers are found. A stream that is shut down can still be read, and one that is dropped ends. Whoever has them proves for each connection that it is still one of the same starter.
#[async_trait::async_trait]
pub trait Servers: Send + Sync {
    async fn find(&self, machine: MachineId, wanted: FindServer) -> Result<FoundServer>;
    async fn connect(&self, machine: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>>;
    /// Everything that runs in a workspace, longest running first.
    async fn list(&self, machine: MachineId, workspace: WorkspaceId) -> Result<Vec<RunningProcess>>;
    async fn show_place(&self, machine: MachineId) -> Result<ShownPlace>;
}

pub struct OnMachines(pub Live);

#[async_trait::async_trait]
impl Servers for OnMachines {
    async fn find(&self, machine: MachineId, wanted: FindServer) -> Result<FoundServer> {
        self.0.ask(machine, FIND_SERVER, &wanted, PATIENCE).await
    }

    async fn connect(&self, machine: MachineId, wanted: &ConnectServer) -> Result<Box<dyn Stream>> {
        let ServerStream { stream } = self.0.ask(machine, CONNECT_SERVER, wanted, PATIENCE).await?;
        let (io, far) = duplex(LARGEST_PART);
        let (is_lost, dropped) = (Arc::new(AtomicBool::new(false)), CancellationToken::new());
        tokio::spawn(carry(self.0.clone(), machine, stream, far, Arc::clone(&is_lost), dropped.clone()));
        Ok(Box::new(Near { io, is_lost, _dropped: dropped.drop_guard() }))
    }

    async fn list(&self, machine: MachineId, workspace: WorkspaceId) -> Result<Vec<RunningProcess>> {
        let wanted = ListProcesses { workspace: Some(workspace) };
        let mut all: Vec<RunningProcess> = self.0.ask(machine, LIST_PROCESSES, &wanted, PATIENCE).await?;
        // A machine has nothing to say about other workspaces.
        all.retain(|one| one.workspace == workspace);
        all.sort_by_key(|one| one.started_at_ms);
        Ok(all)
    }

    async fn show_place(&self, machine: MachineId) -> Result<ShownPlace> {
        self.0.ask(machine, SHOW_PLACE, &(), PATIENCE).await
    }
}

/// The end of a connection that the hub uses.
struct Near {
    io: DuplexStream,
    /// The way to the server broke, so the end isn't the server's.
    is_lost: Arc<AtomicBool>,
    _dropped: DropGuard,
}

impl AsyncRead for Near {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let polled = Pin::new(&mut self.io).poll_read(context, buffer);
        let has_ended = matches!(polled, Poll::Ready(Ok(()))) && buffer.filled().len() == before;
        if has_ended && self.is_lost.load(Ordering::Acquire) {
            return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
        }
        polled
    }
}

impl AsyncWrite for Near {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(context)
    }
}

/// Ends when the server does, or when the other end is dropped. Nothing piles up: the next part is asked for once there
/// is room.
async fn carry(
    live: Live,
    machine: MachineId,
    stream: u64,
    io: DuplexStream,
    is_lost: Arc<AtomicBool>,
    dropped: CancellationToken,
) {
    let (mut from_browser, mut to_browser) = split(io);
    let place = ServerStream { stream };
    let reads = async {
        loop {
            let Ok(part) = live.ask::<StreamPart>(machine, READ_STREAM, &place, READ_PATIENCE).await else {
                return is_lost.store(true, Ordering::Release);
            };
            let Ok(bytes) = STANDARD.decode(part.base64) else {
                return is_lost.store(true, Ordering::Release);
            };
            if to_browser.write_all(&bytes).await.is_err() || part.end {
                return;
            }
        }
    };
    let writes = async {
        let mut buffer = vec![0; LARGEST_PART];
        loop {
            let length = from_browser.read(&mut buffer).await.unwrap_or_default();
            let base64 = STANDARD.encode(buffer.get(..length).unwrap_or_default());
            let part = WriteStream { stream, base64, end: length == 0 };
            let is_taken = live.ask::<()>(machine, WRITE_STREAM, &part, WRITE_PATIENCE).await.is_ok();
            // A server that takes nothing more can still have something to say.
            if part.end || !is_taken {
                return pending().await;
            }
        }
    };
    select! {
        () = reads => {}
        () = writes => {}
        () = dropped.cancelled() => {}
    }
    // Fails if the machine is gone, and then the stream is too.
    live.ask::<()>(machine, CLOSE_STREAM, &place, PATIENCE).await.ok();
}
