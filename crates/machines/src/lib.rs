//! Runners: pairing, their connection, and the commands and events that travel over it.

mod machines_events;
mod commands {
    pub(crate) mod add_account;
    pub(crate) mod add_machine;
    pub(crate) mod connect;
    pub(crate) mod disconnect;
    pub(crate) mod hide_browser_warning;
    pub(crate) mod offer_harnesses;
    pub(crate) mod pair_machine;
    pub(crate) mod put_to_sleep;
    pub(crate) mod receive_events;
    pub(crate) mod remove_account;
    pub(crate) mod remove_machine;
    pub(crate) mod rename_account;
    pub(crate) mod rename_machine;
    pub(crate) mod save_access;
    pub(crate) mod save_harnesses;
    pub(crate) mod send_command;
    pub(crate) mod set_default_account;
    pub(crate) mod withdraw_command;
}
mod machines_accounts;
mod machines_accounts_http;
mod machines_accounts_store;
mod machines_connection;
mod machines_http;
mod machines_live;
mod machines_model;
mod machines_queries;
mod machines_store;

pub use commands::{
    add_account::add_account,
    add_machine::{add_machine, create_machine_code, renew_token},
    disconnect::disconnect_all,
    hide_browser_warning::hide_browser_warning,
    offer_harnesses::offer_harnesses,
    pair_machine::pair_machine,
    put_to_sleep::put_to_sleep,
    remove_account::remove_account,
    remove_machine::remove_machine,
    rename_account::rename_account,
    rename_machine::rename_machine,
    send_command::send_command,
    set_default_account::set_default_account,
    withdraw_command::withdraw_command,
};
pub use machines_accounts::{
    AccountPlace, DefaultAccount, NamedAccount, account_name, accounts, accounts_of, check_account,
    default_account,
};
pub use machines_connection::{Channel, Ended, Listener, Timing, serve_runner};
pub use machines_events::MachineEvent;
pub use machines_http::{open_routes, routes, runner_routes};
pub use machines_live::Live;
pub use machines_model::Machine;
pub use machines_queries::{
    authenticate, check_access, harness_title, machine_name, machines, waiting_work, waits_for_runner,
};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "machines",
        version: 1,
        sql: include_str!("../migrations/0001_machines.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 2,
        sql: include_str!("../migrations/0002_isolation.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 3,
        sql: include_str!("../migrations/0003_offered.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 4,
        sql: include_str!("../migrations/0004_own_code.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 5,
        sql: include_str!("../migrations/0005_asleep.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 6,
        sql: include_str!("../migrations/0006_access.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 7,
        sql: include_str!("../migrations/0007_accounts.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 8,
        sql: include_str!("../migrations/0008_browser_warning.sql"),
    },
    huxflux_store::Migration {
        feature: "machines",
        version: 9,
        sql: include_str!("../migrations/0009_computer.sql"),
    },
];
