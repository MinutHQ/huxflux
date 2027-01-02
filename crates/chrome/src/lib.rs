//! Lets an agent use a tab of its own in the user's Chrome, through the extension in `extension/`.

mod chrome_files;
mod chrome_greeting;
mod chrome_line;
mod chrome_tab;

pub use chrome_files::forget_computer;
pub use chrome_line::{Chrome, ChromePlace};
pub use chrome_tab::{Permit, Tab};
