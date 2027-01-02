//! What devices are told and when, against a real database. The test plays the machine and the devices.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a failed test should stop here"
)]

mod add_device;
mod away;
mod choose;
mod crashes;
mod reading;
mod remove_device;
mod sending;
mod service;
mod set_quiet_hours;
mod support;
mod test_device;
