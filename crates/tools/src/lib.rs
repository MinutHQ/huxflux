//! The hub's tools for its agents, over the Model Context Protocol (MCP).

mod commands {
    pub(crate) mod add_tools;
    pub(crate) mod call_added_tool;
    pub(crate) mod call_tool;
    pub(crate) mod forget_token;
    pub(crate) mod offer_tools;
    pub(crate) mod prepare_call;
    pub(crate) mod save_token;
    pub(crate) mod set_role;
    pub(crate) mod turn_tools;
}
mod tools_added;
mod tools_envelope;
mod tools_http;
mod tools_mcp;
mod tools_model;
mod tools_queries;
mod tools_registry;
mod tools_store;

pub use commands::{
    add_tools::add_tools, call_added_tool::call_added_tool, call_tool::call_tool, forget_token::forget_token,
    offer_tools::offer_tools, prepare_call::prepare_call, save_token::save_token, set_role::set_role,
    turn_tools::turn_tools,
};
pub use tools_added::{AddedCall, AddedTool, Audience, Outside};
pub use tools_envelope::{McpHeaders, McpRefusal, McpRequest};
pub use tools_http::routes;
pub use tools_model::{Definition, Role};
pub use tools_queries::{is_on, members, role, roles, tool_names};
pub use tools_registry::{IsActive, Tool, Tools};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "tools",
        version: 1,
        sql: include_str!("../migrations/0001_tools.sql"),
    },
    huxflux_store::Migration {
        feature: "tools",
        version: 2,
        sql: include_str!("../migrations/0002_members.sql"),
    },
    huxflux_store::Migration {
        feature: "tools",
        version: 3,
        sql: include_str!("../migrations/0003_off.sql"),
    },
    huxflux_store::Migration {
        feature: "tools",
        version: 4,
        sql: include_str!("../migrations/0004_added.sql"),
    },
];
