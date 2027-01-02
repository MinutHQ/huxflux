//! The only place outside an adapter that names a product.

use std::sync::Arc;

use huxflux_git::Git;
use huxflux_vcs::{PlainFolder, Systems};

pub(crate) fn built_in() -> Systems {
    Systems::new(vec![Arc::new(Git), Arc::new(PlainFolder)])
}
