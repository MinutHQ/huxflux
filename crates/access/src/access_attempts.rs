use std::sync::{Mutex, PoisonError};

use huxflux_kernel::{Error, ErrorKind, Result};
use jiff::Timestamp;

use crate::{access_model::Window, commands::use_pairing_code::INVALID_CODE};

/// Limits how often a pairing code can be guessed. One for the whole hub.
#[derive(Debug, Default)]
pub struct Attempts(Mutex<Window>);

impl Attempts {
    /// Runs `pair`, unless there were too many wrong codes. Any other result doesn't count.
    pub async fn limit<T>(&self, pair: impl Future<Output = Result<T>>) -> Result<T> {
        if !self.0.lock().unwrap_or_else(PoisonError::into_inner).attempt(Timestamp::now().as_millisecond()) {
            let text = "Too many wrong codes. Wait a minute and try again.";
            return Err(Error::new(ErrorKind::Limited, "too_many_attempts", text));
        }
        let result = pair.await;
        if !matches!(&result, Err(error) if error.code() == INVALID_CODE) {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).forgive();
        }
        result
    }
}
