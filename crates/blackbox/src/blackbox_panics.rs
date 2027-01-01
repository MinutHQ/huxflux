//! Notes where the program noticed a mistake in itself. The process that started it reads that.

use std::panic::{PanicHookInfo, set_hook, take_hook};

use serde::{Deserialize, Serialize};

use crate::blackbox_folder::Blackbox;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Panicked {
    pub(crate) message: String,
    pub(crate) place: String,
    pub(crate) at_ms: i64,
}

fn file(process: u32) -> String {
    format!("panic-{process}.json")
}

/// From now on, the newest panic of this process is noted. It is still printed too.
pub fn watch_panics(blackbox: Blackbox) {
    let before = take_hook();
    set_hook(Box::new(move |panic| {
        before(panic);
        // Without room on the disk, the report only lacks this.
        blackbox.write(&file(std::process::id()), &Panicked::new(panic)).ok();
    }));
}

impl Panicked {
    fn new(panic: &PanicHookInfo<'_>) -> Self {
        Self {
            message: panic.payload_as_str().unwrap_or("(no message)").into(),
            place: panic.location().map(ToString::to_string).unwrap_or_default(),
            at_ms: jiff::Timestamp::now().as_millisecond(),
        }
    }
}

impl Blackbox {
    /// Deletes it, because another process can get the same number later.
    pub(crate) fn take_panic(&self, process: u32) -> Option<Panicked> {
        let panicked = self.read(&file(process));
        self.delete(&file(process)).ok();
        panicked
    }
}
