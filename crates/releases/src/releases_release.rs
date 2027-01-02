use std::{
    collections::BTreeMap,
    env::{self, consts},
    io,
    path::PathBuf,
    time::Duration,
};

use huxflux_kernel::FileHash;
use jiff::Timestamp;
use semver::Version;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which versions the user wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    #[default]
    Stable,
    /// New things first, tried out less.
    Beta,
}

impl Channel {
    /// The one that a version came from.
    pub fn of(version: &Version) -> Self {
        if version.pre.is_empty() { Self::Stable } else { Self::Beta }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

/// What is signed: one version, and what each kind of computer downloads.
///
/// An older program reads this too, so everything that is added later must be optional.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub channel: Channel,
    pub released_at: Timestamp,
    /// What is new, for the user.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// By target, such as `linux-x86_64`.
    pub programs: BTreeMap<String, Program>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Note {
    pub title: String,
    pub text: String,
}

/// An archive with the programs for one kind of computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    /// Can be relative to where the release was read.
    pub url: String,
    pub size: u64,
    pub sha256: FileHash,
}

/// The kind of computer that this program was made for.
pub fn target() -> String {
    format!("{}-{}", consts::OS, consts::ARCH)
}

/// The version of this program. It is 0.0.0 if it wasn't made for a release.
pub fn running() -> Version {
    running_text().parse().unwrap_or(Version::new(0, 0, 0))
}

pub fn running_text() -> &'static str {
    given("HUXFLUX_TEST_VERSION").map_or(env!("CARGO_PKG_VERSION"), |given| Box::leak(given.into_boxed_str()))
}

/// Where this program is, without links.
pub fn running_program() -> io::Result<PathBuf> {
    given("HUXFLUX_TEST_PROGRAM").map_or_else(env::current_exe, |given| Ok(given.into()))?.canonicalize()
}

/// A new version that works this long is kept.
pub fn trial() -> Duration {
    let seconds = given("HUXFLUX_TEST_TRIAL").and_then(|seconds| seconds.parse().ok());
    Duration::from_secs(seconds.unwrap_or(10))
}

/// Making the program twice only to test an update would take minutes, so a script can stand in for it.
#[expect(clippy::disallowed_methods, reason = "only for tests")]
fn given(name: &str) -> Option<String> {
    if cfg!(debug_assertions) { env::var(name).ok() } else { None }
}
