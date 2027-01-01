use huxflux_access::{end_connect_requests, next_connect_end};
use huxflux_files::stop_using;
use huxflux_kernel::{Error, Service};
use huxflux_store::Store;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

/// Ends the requests of systems that want to connect, when the user doesn't decide in time.
pub struct ConnectService(pub Store);

fn failed(error: &Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

#[async_trait::async_trait]
impl Service for ConnectService {
    fn name(&self) -> &'static str {
        "connect"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before reading, so that nothing falls in between.
        let mut live = self.0.subscribe();
        loop {
            let next = self.0.read(next_connect_end).await.map_err(|error| failed(&error))?;
            let too_late = async {
                match next {
                    Some(at_ms) => self.0.clock.until(at_ms).await,
                    None => std::future::pending().await,
                }
            };
            let changed = async {
                loop {
                    match live.recv().await {
                        Ok(event) if !event.kind.starts_with("connect_request.") => {}
                        Err(RecvError::Closed) => std::future::pending().await,
                        _ => return,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = changed => {}
                () = too_late => self.end().await.map_err(|error| failed(&error))?,
            }
        }
    }
}

impl ConnectService {
    async fn end(&self) -> Result<(), Error> {
        let end = self.0.write(|tx| {
            for id in end_connect_requests(tx)? {
                stop_using(tx, &format!("connect-request:{id}"))?;
            }
            Ok(())
        });
        end.await
    }
}
