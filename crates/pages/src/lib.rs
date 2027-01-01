//! Lets an agent open web pages in a browser on its machine, to test what it builds.

mod pages_acts;
mod pages_awaited;
mod pages_beside;
mod pages_box;
mod pages_driven;
mod pages_driver;
mod pages_hold;
mod pages_keys;
mod pages_line;
mod pages_look;
mod pages_messages;
mod pages_stream;
mod pages_tabs;
mod pages_text;
mod pages_user;
mod pages_view;
mod pages_words;

pub use pages_beside::clear_left;
pub use pages_box::{Pages, Part, Place, Way};
pub use pages_driver::{Driver, Programs, StreamAt};
pub use pages_text::{from_page, start_of};
pub use pages_words::{Step, understood};
