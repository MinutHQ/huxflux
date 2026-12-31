//! The user's access to services. An agent's requests get it on their way out, so the agent never sees it.

use std::fmt;

use huxflux_kernel::CredentialId;
use serde::{Deserialize, Serialize};

use crate::Host;

/// What a program finds in place of a password that is added outside.
pub const NO_SECRET: &str = "set-outside";

/// One that an agent may use. Machines keep this on disk, so it doesn't have the secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsedCredential {
    pub id: CredentialId,
    /// Changes with every change, so that programs with the old one are replaced.
    pub version: u32,
    pub name: String,
    pub hosts: Vec<Host>,
    /// Variables that get a value without a meaning, for programs that don't start without them.
    pub variables: Vec<String>,
}

/// Programs that are running can't use it anymore, from this moment on.
pub const FORGET_CREDENTIAL: &str = "forget_credential";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetCredential {
    pub id: CredentialId,
}

/// A secret that an agent's programs get in a variable. The machine asks for it like for a header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadableSecret {
    pub id: CredentialId,
    /// Changes with every change, so that programs with the old one are replaced.
    pub version: u32,
    pub name: String,
    pub variable: String,
}

/// What to add to a request. A machine asks for it with `GET /v1/credentials/{id}/header`, and keeps it only in memory.
/// For a readable secret, `name` is the variable.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialHeader {
    pub name: String,
    pub value: String,
}

/// Never shows the value, so it can't reach a log.
impl fmt::Debug for CredentialHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CredentialHeader({}: …)", self.name)
    }
}
