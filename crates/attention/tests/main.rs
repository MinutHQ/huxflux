//! What waits for the user, against a real database. The test plays the machine and the code host.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

mod bots;
mod led_work;
mod needs;
mod outside_agents;
mod service;
mod support;
mod usage_limits;
