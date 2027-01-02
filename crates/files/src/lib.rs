//! Files in messages: uploads that can continue, storage by content, and safe downloads.

mod commands {
    pub(crate) mod add_part;
    pub(crate) mod find_missing;
    pub(crate) mod keep_picture;
    pub(crate) mod remove_unused;
    pub(crate) mod save_file;
    pub(crate) mod start_upload;
    pub(crate) mod stop_using;
    pub(crate) mod use_file;
}
mod files_disk;
mod files_http;
mod files_model;
mod files_pictures;
mod files_queries;
mod files_receive;
mod files_store;
mod files_zip;

pub use commands::{
    find_missing::find_missing, keep_picture::keep_picture, save_file::save_file, stop_using::stop_using,
    use_file::use_file,
};
pub use files_disk::Files;
pub use files_http::routes;
pub use files_model::{Limits, StoredFile, Upload, Who, attachment, is_picture};
pub use files_pictures::Pixels;
pub use files_queries::{file_for, uses_of};
pub use files_receive::receive_file;
pub use files_zip::ZipEntry;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "files",
        version: 1,
        sql: include_str!("../migrations/0001_files.sql"),
    },
    huxflux_store::Migration {
        feature: "files",
        version: 2,
        sql: include_str!("../migrations/0002_pictures.sql"),
    },
];
