//! Runs everything on threads of its own, so that no app has to wait and none needs a runtime.

use std::time::Duration;

use tokio::runtime::{Builder, Handle, Runtime};
use tokio_util::task::AbortOnDropHandle;

use crate::sdk_problem::{Problem, Result};

/// Everything here waits for the network most of the time.
const THREADS: usize = 2;
const AFTER_PANIC: Duration = Duration::from_secs(1);

/// Ends all work when the last one that an app has goes away.
pub(crate) struct Threads(Option<Runtime>);

#[derive(Clone, Debug)]
pub(crate) struct Work(Handle);

impl Threads {
    pub(crate) fn start() -> Result<Self> {
        let runtime =
            Builder::new_multi_thread().worker_threads(THREADS).thread_name("huxflux").enable_all().build();
        Ok(Self(Some(runtime.map_err(Problem::internal)?)))
    }

    pub(crate) fn work(&self) -> Result<Work> {
        let runtime = self.0.as_ref().ok_or_else(|| Problem::internal("it has ended"))?;
        Ok(Work(runtime.handle().clone()))
    }
}

impl Drop for Threads {
    fn drop(&mut self) {
        // The usual way waits, and isn't allowed everywhere that an app can drop this.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

impl Work {
    /// Any thread can wait for this. A panic becomes an error, and dropping it ends the work.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        AbortOnDropHandle::new(self.0.spawn(work)).await.map_err(Problem::of)?
    }

    /// The same, but the work is finished even if nobody waits for it any more.
    pub(crate) async fn finish<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        self.0.spawn(work).await.map_err(Problem::of)?
    }

    /// For code that starts work by itself.
    pub(crate) fn within<T>(&self, start: impl FnOnce() -> T) -> T {
        let _here = self.0.enter();
        start()
    }

    pub(crate) fn start<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> AbortOnDropHandle<T> {
        AbortOnDropHandle::new(self.0.spawn(work))
    }

    /// For what nobody waits for.
    pub(crate) fn let_go(&self, work: impl Future<Output = ()> + Send + 'static) {
        drop(self.0.spawn(work));
    }

    /// Starts it again after a panic, until it is dropped or has ended. `panicked` tells others.
    pub(crate) fn keep<F: Future<Output = ()> + Send + 'static>(
        &self,
        work: impl Fn() -> F + Send + 'static,
        panicked: impl Fn(Problem) + Send + 'static,
    ) -> AbortOnDropHandle<()> {
        let inner = self.clone();
        self.start(async move {
            while let Err(ended) = inner.start(work()).await {
                panicked(Problem::of(ended));
                tokio::time::sleep(AFTER_PANIC).await;
            }
        })
    }
}

/// The disk and a keychain can be slow.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(Problem::of)?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use futures_util::FutureExt;

    use super::*;

    /// Without a runtime around it, as in an app.
    #[expect(clippy::disallowed_methods, reason = "there are no worker threads to block")]
    fn wait<T>(work: impl Future<Output = T>) -> T {
        let mut work = Box::pin(work);
        loop {
            if let Some(result) = work.as_mut().now_or_never() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_panic_is_an_error_and_the_rest_goes_on() {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let threads = Threads::start().unwrap();
        let work = threads.work().unwrap();
        let failed = wait(work.run::<()>(async { panic!("a mistake") }));
        assert_eq!(failed.unwrap_err().code, "internal");
        assert_eq!(wait(work.run(async { Ok(1) })), Ok(1));

        let told = std::sync::Arc::new(AtomicU32::new(0));
        let tell = std::sync::Arc::clone(&told);
        let kept = work.keep(
            || async {
                assert!(STARTED.fetch_add(1, Ordering::Relaxed) > 0, "only the first time");
            },
            move |_| {
                tell.fetch_add(1, Ordering::Relaxed);
            },
        );
        wait(kept).unwrap();
        assert_eq!((STARTED.load(Ordering::Relaxed), told.load(Ordering::Relaxed)), (2, 1));
    }
}
