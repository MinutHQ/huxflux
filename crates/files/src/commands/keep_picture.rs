use huxflux_kernel::{Error, FileHash, Result};
use huxflux_store::Tx;

use crate::{commands::use_file::use_file, files_model::Who};

/// Big pictures would be loaded again with every chat that shows them.
const MOST_BYTES: u64 = 1024 * 1024;

/// Keeps a small picture that the user uploaded, such as for the name of a bot.
pub fn keep_picture(tx: &mut Tx<'_>, hash: FileHash, used_by: &str) -> Result<()> {
    let file = use_file(tx, Who::User, hash, &[Who::User], used_by)?;
    if file.media_type.is_none() || file.size > MOST_BYTES {
        return Err(Error::invalid("not_a_picture", "Use a PNG, JPEG, GIF or WebP of at most 1 MB."));
    }
    Ok(())
}
