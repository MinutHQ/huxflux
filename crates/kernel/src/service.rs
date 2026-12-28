use std::{future::Future, time::Duration};
use tokio::{
    sync::mpsc,
    task::{AbortHandle, JoinHandle},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

/// A long-running part that owns its state and cleans up after itself.
#[async_trait::async_trait]
pub trait Service: Send + 'static {
    fn name(&self) -> &'static str;
    /// Runs until `stop` fires, then cleans up its own resources and returns.
    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()>;
}

struct Running {
    name: &'static str,
    stop: CancellationToken,
    task: JoinHandle<anyhow::Result<()>>,
    abort: AbortHandle,
}

/// Starts services together and stops them one by one, in reverse order.
///
/// If one exits early, fails or panics, the others are stopped and the error is returned.
pub struct Supervisor {
    grace: Duration,
    services: Vec<Box<dyn Service>>,
}

impl Supervisor {
    /// `grace` is how long each service gets to stop before it is abandoned.
    pub fn new(grace: Duration) -> Self {
        Self { grace, services: Vec::new() }
    }
    /// Add in dependency order. Services stop in the reverse order.
    #[must_use]
    pub fn with(mut self, service: impl Service) -> Self {
        self.services.push(Box::new(service));
        self
    }

    pub async fn run(self, stop_requested: impl Future<Output = ()>) -> anyhow::Result<()> {
        let (exited, mut first_exit) = mpsc::channel(self.services.len().max(1));
        let mut running: Vec<Running> = self
            .services
            .into_iter()
            .map(|service| {
                let (name, stop, exited) = (service.name(), CancellationToken::new(), exited.clone());
                let inner = tokio::spawn(service.run(stop.clone()));
                let abort = inner.abort_handle();
                let task = tokio::spawn(async move {
                    let result = inner.await.unwrap_or_else(|e| Err(anyhow::anyhow!("panicked: {e}")));
                    // Fails only when the supervisor is gone, and then nobody needs the name.
                    exited.send(name).await.ok();
                    result
                });
                Running { name, stop, task, abort }
            })
            .collect();

        let early = tokio::select! { () = stop_requested => None, name = first_exit.recv() => name };
        let mut outcome = match early {
            Some(n) => Err(anyhow::anyhow!("{n} exited unexpectedly")),
            None => Ok(()),
        };

        while let Some(mut service) = running.pop() {
            service.stop.cancel();
            let failure = match timeout(self.grace, &mut service.task).await {
                Ok(Ok(Ok(()))) => continue,
                Ok(Ok(Err(e))) => e,
                Ok(Err(e)) => e.into(),
                Err(_) => {
                    service.abort.abort();
                    anyhow::anyhow!("did not stop in time")
                }
            };
            let failure = failure.context(service.name);
            outcome = match outcome {
                Ok(()) => Err(failure),
                Err(first) => Err(first.context(format!("{failure:#}"))),
            };
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    type Log = Arc<Mutex<Vec<&'static str>>>;
    enum Mode {
        Clean,
        Hang,
        Fail,
        Panic,
    }
    struct Fake(&'static str, Mode, Log);
    #[async_trait::async_trait]
    impl Service for Fake {
        fn name(&self) -> &'static str {
            self.0
        }
        async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
            match self.1 {
                Mode::Fail => anyhow::bail!("boom"),
                Mode::Panic => panic!("bug"),
                _ => {}
            }
            stop.cancelled().await;
            if matches!(self.1, Mode::Hang) {
                std::future::pending::<()>().await;
            }
            self.2.lock().unwrap().push(self.0);
            Ok(())
        }
    }
    fn sup() -> Supervisor {
        Supervisor::new(Duration::from_millis(100))
    }
    #[tokio::test]
    async fn stops_in_reverse_order() {
        let l = Log::default();
        sup()
            .with(Fake("store", Mode::Clean, l.clone()))
            .with(Fake("api", Mode::Clean, l.clone()))
            .run(async {})
            .await
            .unwrap();
        assert_eq!(*l.lock().unwrap(), ["api", "store"]);
    }
    #[tokio::test]
    async fn hung_service_cannot_block_exit() {
        let l = Log::default();
        let e = sup().with(Fake("jobs", Mode::Hang, l)).run(async {}).await.unwrap_err();
        assert_eq!(format!("{e:#}"), "jobs: did not stop in time");
    }
    #[tokio::test]
    async fn failure_and_panic_stop_the_rest() {
        for (m, want) in [(Mode::Fail, "boom"), (Mode::Panic, "panicked")] {
            let l = Log::default();
            let e = sup()
                .with(Fake("store", Mode::Clean, l.clone()))
                .with(Fake("bad", m, l.clone()))
                .run(std::future::pending())
                .await
                .unwrap_err();
            assert_eq!(*l.lock().unwrap(), ["store"]);
            let s = format!("{e:#}");
            assert!(s.contains("bad exited unexpectedly") && s.contains(want), "{s}");
        }
    }
}
