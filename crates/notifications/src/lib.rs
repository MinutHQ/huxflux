//! Decides what the user's devices are told, and when. How it gets there is up to each `Way`.

mod notifications_events;
mod commands {
    pub(crate) mod add_device;
    pub(crate) mod choose;
    pub(crate) mod remove_device;
    pub(crate) mod set_quiet_hours;
    pub(crate) mod test_device;
}
mod notifications_alarm;
mod notifications_away;
mod notifications_courier;
mod notifications_http;
mod notifications_looking;
mod notifications_model;
mod notifications_notice;
mod notifications_plan;
mod notifications_queries;
mod notifications_quiet;
mod notifications_store;
mod notifications_way;

pub use commands::{
    add_device::add_device, choose::choose, remove_device::remove_device, set_quiet_hours::set_quiet_hours,
    test_device::test_device,
};
pub use notifications_alarm::{Alarm, alarm};
pub use notifications_away::Away;
pub use notifications_courier::{Courier, NotificationsService, Step};
pub use notifications_events::NotificationEvent;
pub use notifications_http::routes;
pub use notifications_looking::{Lookers, Looking};
pub use notifications_model::{Choice, Device, NewDevice, Overview};
pub use notifications_notice::{Content, MAX_BYTES, News, Notice, Topic};
pub use notifications_queries::overview;
pub use notifications_quiet::QuietHours;
pub use notifications_way::{Address, Failure, Prepared, Way, Ways};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "notifications",
        version: 1,
        sql: include_str!("../migrations/0001_notifications.sql"),
    },
    huxflux_store::Migration {
        feature: "notifications",
        version: 2,
        sql: include_str!("../migrations/0002_sealed.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
