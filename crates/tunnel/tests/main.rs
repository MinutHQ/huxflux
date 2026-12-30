//! Two ends in one process, with someone between them who can read and change everything.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failed test should stop here")]

mod secure;
