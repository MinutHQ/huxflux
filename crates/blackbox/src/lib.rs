//! What is saved on a computer when a part of Huxflux ends unexpectedly. Nothing of it ever leaves by itself.

mod blackbox_diagnosis;
mod blackbox_end;
mod blackbox_folder;
mod blackbox_hide;
mod blackbox_panics;
mod blackbox_running;
mod blackbox_starts;

pub use blackbox_diagnosis::{Diagnosis, last_lines};
pub use blackbox_end::{end_of, is_crash};
pub use blackbox_folder::{About, Blackbox, Crash};
pub use blackbox_hide::Hide;
pub use blackbox_panics::watch_panics;
pub use blackbox_running::{Running, Unfinished, boot, system};
pub use blackbox_starts::Starts;
