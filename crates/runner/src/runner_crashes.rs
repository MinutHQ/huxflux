//! Tells the hub about earlier crashes on this machine.

use huxflux_kernel::Result;
use huxflux_protocol::{CRASH_REPORTED, ForgetCrash};
use tokio::task::spawn_blocking;

use crate::{runner_buffer::Write, runner_commands::Tools};

impl Tools {
    /// Each one once, and only after it is safely in the buffer.
    pub(crate) async fn report_crashes(&self) -> Result<()> {
        let Some(blackbox) = self.setup.blackbox.clone() else { return Ok(()) };
        let reading = blackbox.clone();
        for report in spawn_blocking(move || reading.unreported()).await? {
            let data = serde_json::to_value(&report)?;
            self.buffer.add(Write::Event { kind: CRASH_REPORTED, data }).await?;
            let saving = blackbox.clone();
            // Without room on the disk, the hub gets it again and ignores it.
            if let Err(error) = spawn_blocking(move || saving.reported(report.id)).await? {
                tracing::warn!("remembering what the hub knows about crashes failed: {error}");
            }
        }
        Ok(())
    }

    /// The user deleted it in an app.
    pub(crate) async fn forget_crash(&self, ForgetCrash { id }: ForgetCrash) -> Result<()> {
        let Some(blackbox) = self.setup.blackbox.clone() else { return Ok(()) };
        Ok(spawn_blocking(move || blackbox.remove(id)).await??)
    }
}
