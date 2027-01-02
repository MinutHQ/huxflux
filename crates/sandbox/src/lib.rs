//! Limits what an agent's programs can reach. What is not given to them doesn't exist for them.

mod sandbox_back;
mod sandbox_credentials;
mod sandbox_door;
mod sandbox_exit;
#[cfg(target_os = "linux")]
mod sandbox_guard;
mod sandbox_keeper;
mod sandbox_linux;
mod sandbox_mac;
mod sandbox_outlet;
mod sandbox_places;
mod sandbox_process;
mod sandbox_proxy;
mod sandbox_rules;
mod sandbox_surroundings;
mod sandbox_tools;

pub use sandbox_back::{Back, Localhost};
pub use sandbox_credentials::{Credential, Switch};
pub use sandbox_door::Stream;
pub use sandbox_exit::Exit;
pub use sandbox_outlet::Outlet;
pub use sandbox_places::{Instead, Locked, OnMac, Places, Protected, chosen_folder};
pub use sandbox_process::{PROXY_PORT, Ready, Restricted, TOOLS_PORT, Tool};
pub use sandbox_rules::Rules;
pub use sandbox_tools::ToolsAddress;
