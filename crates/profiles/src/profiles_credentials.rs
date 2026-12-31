//! The user's access to services, set up once. Pure.

use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::{CredentialId, Error, ProfileId, Result, check_name};
use huxflux_protocol::{CredentialHeader, Host, ReadableSecret, UsedCredential};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const LONGEST: usize = 8 * 1024;
const MOST_HOSTS: usize = 50;
/// They say where a request goes and where it ends, so they are never a credential.
const NOT_FOR_CREDENTIALS: [&str; 8] =
    ["connection", "content-length", "expect", "host", "te", "trailer", "transfer-encoding", "upgrade"];

/// Its secret is never shown again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Credential {
    pub id: CredentialId,
    #[serde(flatten)]
    pub content: CredentialContent,
    /// Its secret was lost with the key of the hub, so nobody can use it until the user gives it again.
    pub needs_secret: bool,
}

/// With where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct CredentialUse {
    #[serde(flatten)]
    pub credential: Credential,
    pub profiles: Vec<ProfileId>,
    /// Who got it besides those: `default` for everyone, a project, an agent, or the machine of a sandbox.
    pub given_to: Vec<String>,
    /// When an agent last started a turn that it could use it in. Single requests aren't recorded.
    pub last_turn_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CredentialContent {
    /// Such as the service it is for.
    pub name: String,
    /// Where it is added to encrypted requests. Agents that use it can reach these.
    pub hosts: Vec<Host>,
    pub sent_as: SentAs,
    /// Variables that get a value without a meaning, for programs that don't start without them, such as `GH_TOKEN`.
    #[serde(default)]
    pub variables: Vec<String>,
}

/// What the service expects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SentAs {
    /// `Authorization: Bearer …`, as most services want it.
    Bearer,
    /// A password for this user name. Repositories and most package registries want it like this.
    Password { user: String },
    /// A header of its own, such as `X-Api-Key`.
    Header { name: String },
    /// Huxflux doesn't send it. The agent's programs read it from this variable, so the agent can read it too. It has
    /// no hosts, and works also without limits.
    Variable { name: String },
}

/// How an agent has it.
pub(crate) enum Used {
    Hidden(UsedCredential),
    Readable(ReadableSecret),
}

/// They decide which programs run or whom those trust.
const NOT_FOR_SECRETS: [&str; 9] =
    ["PATH", "HOME", "SHELL", "USER", "IFS", "ENV", "BASH_ENV", "PYTHONPATH", "PERL5LIB"];
const NOT_IN_SECRETS: [&str; 10] =
    ["LD_", "DYLD_", "HUX", "SSL_", "PROXY", "COMMAND", "CONFIG", "OPTIONS", "ASKPASS", "EDITOR"];

#[derive(Clone, Deserialize, ToSchema)]
pub struct NewCredential {
    #[serde(flatten)]
    pub content: CredentialContent,
    /// The token or password. Can be left out when something else is changed.
    pub secret: Option<String>,
}

impl CredentialContent {
    pub fn checked(self) -> Result<Self> {
        let refused = |why: &str| Err(Error::invalid("invalid_credential", why));
        let name = check_name(&self.name)?.to_owned();
        let is_readable = matches!(self.sent_as, SentAs::Variable { .. });
        if is_readable && !(self.hosts.is_empty() && self.variables.is_empty()) {
            return refused("A secret that programs read is sent nowhere by Huxflux, so it has no hosts.");
        }
        if !is_readable && self.hosts.is_empty() || self.hosts.len() > MOST_HOSTS {
            return refused("Say for which hosts it is, at most 50.");
        }
        let is_plain = |text: &str| {
            !text.is_empty()
                && text.len() <= 100
                && text.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        };
        match &self.sent_as {
            SentAs::Header { name }
                if !is_plain(name) || NOT_FOR_CREDENTIALS.contains(&name.to_ascii_lowercase().as_str()) =>
            {
                return refused("A credential can't be sent in this header.");
            }
            SentAs::Password { user } if user.contains(':') || !is_visible(user) => {
                return refused("This can't be a user name.");
            }
            SentAs::Variable { name } if !is_plain(name) || !is_harmless(name) => {
                return refused("Use another name for the variable, such as DB_PASSWORD.");
            }
            _ => {}
        }
        if self.variables.len() > 10
            || !self.variables.iter().all(|name| is_plain(name) && !name.contains('-'))
        {
            return refused("Give at most 10 names of variables, such as GH_TOKEN.");
        }
        Ok(Self { name, ..self })
    }

    pub(crate) fn header(&self, secret: &str) -> CredentialHeader {
        let authorization = |value: String| CredentialHeader { name: "authorization".into(), value };
        match &self.sent_as {
            SentAs::Bearer => authorization(format!("Bearer {secret}")),
            SentAs::Password { user } => {
                authorization(format!("Basic {}", BASE64_STANDARD.encode(format!("{user}:{secret}"))))
            }
            SentAs::Header { name } => {
                CredentialHeader { name: name.to_ascii_lowercase(), value: secret.to_owned() }
            }
            SentAs::Variable { name } => CredentialHeader { name: name.clone(), value: secret.to_owned() },
        }
    }

    pub(crate) fn used(self, id: CredentialId, version: u32) -> Used {
        let Self { name, hosts, variables, sent_as } = self;
        if let SentAs::Variable { name: variable } = sent_as {
            return Used::Readable(ReadableSecret { id, version, name, variable });
        }
        Used::Hidden(UsedCredential { id, version, name, hosts, variables })
    }
}

fn is_harmless(variable: &str) -> bool {
    let name = variable.to_ascii_uppercase();
    !name.contains('-')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !NOT_FOR_SECRETS.contains(&name.as_str())
        && !NOT_IN_SECRETS.iter().any(|part| name.contains(part))
}

pub(crate) fn check_secret(secret: &str) -> Result<&str> {
    let secret = secret.trim();
    if secret.is_empty() || secret.len() > LONGEST || !is_visible(secret) {
        let text = "This is not a token or password: it is empty, too long, or has unusual characters.";
        return Err(Error::invalid("invalid_secret", text));
    }
    Ok(secret)
}

/// More could end the header that it is sent in.
fn is_visible(text: &str) -> bool {
    text.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent_as(sent_as: SentAs) -> CredentialContent {
        let hosts = vec!["a.dev".parse().unwrap()];
        CredentialContent { name: "A".into(), hosts, sent_as, variables: vec!["A_TOKEN".into()] }
    }

    #[test]
    fn a_service_gets_what_it_expects() {
        for (how, name, value) in [
            (SentAs::Bearer, "authorization", "Bearer s3cret"),
            (SentAs::Password { user: "me".into() }, "authorization", "Basic bWU6czNjcmV0"),
            (SentAs::Header { name: "X-Api-Key".into() }, "x-api-key", "s3cret"),
        ] {
            let header = sent_as(how).checked().unwrap().header("s3cret");
            assert_eq!((header.name.as_str(), header.value.as_str()), (name, value));
            assert!(!format!("{header:?}").contains(value));
        }
    }

    #[test]
    fn a_secret_for_programs_has_a_harmless_variable_and_no_hosts() {
        let inside = |name: &str| {
            let sent_as = SentAs::Variable { name: name.into() };
            CredentialContent { name: "A".into(), hosts: Vec::new(), sent_as, variables: Vec::new() }
        };
        assert_eq!(inside("DB_PASSWORD").checked().unwrap().header("x").name, "DB_PASSWORD");
        for name in ["PATH", "path", "LD_PRELOAD", "HUXFLUX_HOME", "https_proxy", "A-B", "1A", "", "A=B"] {
            assert_eq!(inside(name).checked().unwrap_err().code(), "invalid_credential", "{name}");
        }
        let hosts = vec!["a.dev".parse().unwrap()];
        assert!(CredentialContent { hosts, ..inside("DB_PASSWORD") }.checked().is_err());
    }

    #[test]
    fn what_could_change_the_request_is_refused() {
        for name in ["Host", "transfer-encoding", "a b", "a:", "a\r\nb", ""] {
            let checked = sent_as(SentAs::Header { name: name.into() }).checked();
            assert_eq!(checked.unwrap_err().code(), "invalid_credential", "{name}");
        }
        assert!(sent_as(SentAs::Password { user: "a:b".into() }).checked().is_err());
        assert!(CredentialContent { hosts: Vec::new(), ..sent_as(SentAs::Bearer) }.checked().is_err());
        let variables = vec!["A=B".into()];
        assert!(CredentialContent { variables, ..sent_as(SentAs::Bearer) }.checked().is_err());
        assert_eq!(check_secret(" abc\n").unwrap(), "abc");
        for secret in ["", " ", "a\nb", "å", &"a".repeat(9000)] {
            assert_eq!(check_secret(secret).unwrap_err().code(), "invalid_secret");
        }
    }
}
