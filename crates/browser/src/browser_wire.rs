use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

use bytes::{Buf, Bytes};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Smaller than what the relay accepts in one message.
const LARGEST: usize = 64 * 1024;

type Send = dyn Fn(&[u8]);

/// The page's WebSocket as a stream of bytes.
///
/// A page can't ask a WebSocket to wait, so what arrives is kept until it is read.
#[derive(Clone)]
pub struct Wire {
    send: Rc<Send>,
    arrived: Rc<RefCell<Arrived>>,
}

#[derive(Default)]
struct Arrived {
    bytes: VecDeque<Bytes>,
    has_ended: bool,
    reader: Option<Waker>,
}

impl Wire {
    pub fn new(send: impl Fn(&[u8]) + 'static) -> Self {
        Self { send: Rc::new(send), arrived: Rc::default() }
    }

    pub fn receive(&self, bytes: Bytes) {
        let mut arrived = self.arrived.borrow_mut();
        arrived.bytes.push_back(bytes);
        wake(arrived.reader.take());
    }

    /// The WebSocket is closed.
    pub fn end(&self) {
        let mut arrived = self.arrived.borrow_mut();
        arrived.has_ended = true;
        wake(arrived.reader.take());
    }

    fn check_open(&self) -> io::Result<()> {
        if self.arrived.borrow().has_ended { Err(io::ErrorKind::BrokenPipe.into()) } else { Ok(()) }
    }
}

fn wake(reader: Option<Waker>) {
    if let Some(reader) = reader {
        reader.wake();
    }
}

impl AsyncRead for Wire {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut arrived = self.arrived.borrow_mut();
        let Some(first) = arrived.bytes.front_mut() else {
            if arrived.has_ended {
                return Poll::Ready(Ok(()));
            }
            arrived.reader = Some(context.waker().clone());
            return Poll::Pending;
        };
        into.put_slice(&first.split_to(first.len().min(into.remaining())));
        if !first.has_remaining() {
            arrived.bytes.pop_front();
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Wire {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.check_open()?;
        let now = bytes.get(..LARGEST).unwrap_or(bytes);
        (self.send)(now);
        Poll::Ready(Ok(now.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.check_open())
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
