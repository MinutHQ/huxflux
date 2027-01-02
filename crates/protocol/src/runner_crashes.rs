use huxflux_kernel::CrashId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Something on this machine ended unexpectedly. Its content is a `CrashReport`.
pub const CRASH_REPORTED: &str = "crash.reported";

/// The user deleted a report.
pub const FORGET_CRASH: &str = "forget_crash";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetCrash {
    pub id: CrashId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CrashedPart {
    Hub,
    Runner,
    /// The process that starts the hub and the runner again.
    Main,
    Plugin,
}

/// Passwords, keys and the name of the home folder were removed before it was saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CrashReport {
    pub id: CrashId,
    pub part: CrashedPart,
    /// Which one, if it was a plugin.
    pub plugin: Option<String>,
    /// The name of the computer.
    pub computer: String,
    /// When it ended, or when that was noticed. Unix time in milliseconds.
    pub at_ms: i64,
    /// Of Huxflux.
    pub version: String,
    /// Such as `macOS 26.1, aarch64`.
    pub system: String,
    pub ended: CrashEnd,
    pub panic: Option<CrashPanic>,
    /// How often this part ended unexpectedly in the last 24 hours, with this time.
    pub lately: u32,
    /// The last lines that it wrote to its log.
    pub log: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CrashEnd {
    /// Missing if it was ended from outside, or if nobody was there to see it.
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// The same for people, in English.
    pub text: String,
}

/// A mistake in the program that it noticed itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CrashPanic {
    pub message: String,
    /// The file and line in the code of Huxflux.
    pub place: String,
}
