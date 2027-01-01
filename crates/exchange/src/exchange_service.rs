use std::time::Duration;

use huxflux_artifacts::offer_data_tool;
use huxflux_kernel::Service;
use huxflux_tools::turn_tools;
use tokio::{sync::broadcast::error::RecvError, time::sleep};
use tokio_util::sync::CancellationToken;

use crate::{
    commands::plan_push::PUSH_PLANNED, exchange_servers::Exchange, exchange_store::servers,
    exchange_tools::PUSH_ARTIFACT,
};

/// A computer that was asleep notices within this time that something is due.
const LONGEST_SLEEP: Duration = Duration::from_mins(1);

/// Sends what agents may push. It is in the database, so a restart loses nothing.
pub struct ExchangeService(pub Exchange);

#[async_trait::async_trait]
impl Service for ExchangeService {
    fn name(&self) -> &'static str {
        "exchange"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let exchange = self.0;
        let store = exchange.web.store.clone();
        let mut events = store.subscribe();
        // Without another server, no agent hears of this.
        let offer = store.write(|tx| {
            let is_connected = !servers(tx.connection())?.is_empty();
            turn_tools(tx, &[PUSH_ARTIFACT], is_connected)?;
            offer_data_tool(tx)
        });
        offer.await.map_err(|error| anyhow::anyhow!("{error}"))?;
        loop {
            let next = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                next = exchange.push_due() => next.map_err(|error| anyhow::anyhow!("{error}"))?,
            };
            let left = next.map(|next| next.saturating_sub(store.clock.now().as_millisecond()).max(1));
            let left = left.map_or(LONGEST_SLEEP, |left| Duration::from_millis(left.unsigned_abs()));
            let news = async {
                loop {
                    match events.recv().await {
                        Ok(event) if event.kind == PUSH_PLANNED => return,
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => return,
                        Err(RecvError::Closed) => std::future::pending().await,
                    }
                }
            };
            tokio::select! {
                () = stop.cancelled() => return Ok(()),
                () = news => {}
                () = sleep(left.min(LONGEST_SLEEP)) => {}
            }
        }
    }
}
