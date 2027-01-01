//! Lets an agent open web pages in a browser on its machine, to test what it builds.

mod pages_box;
mod pages_driver;
mod pages_messages;
mod pages_stream;
mod pages_text;
mod pages_user;
mod pages_words;

pub use pages_box::{Pages, Part, Place};
pub use pages_driver::{Driver, Programs, StreamAt};
pub use pages_text::{from_page, start_of};
pub use pages_words::{Step, understood};
