//! Passwords and keys that an agent asks for, so that the user can give them without a message. Pure.

use huxflux_kernel::{AgentId, CredentialId, Error, ProjectId, RequestId, Result};
use huxflux_profiles::{CredentialContent, NewCredential, SentAs};
use huxflux_protocol::Host;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const LONGEST_REASON: usize = 500;
const MOST_HOSTS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretState {
    Waiting,
    /// The agent goes on without it, and the user can still give it.
    Later,
    Ready,
    Refused,
}

/// Something secret that an agent needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecretRequest {
    pub id: RequestId,
    pub agent: AgentId,
    pub project: Option<ProjectId>,
    pub state: SecretState,
    #[serde(flatten)]
    pub wanted: WantedSecret,
    pub asked_at_ms: i64,
}

/// The agent's words. Show them as such, because it can be mistaken or misled. Only what the user sends applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WantedSecret {
    pub why: String,
    /// What the form starts with. The user can change all of it.
    pub suggested: CredentialContent,
}

/// What the agent sends.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    pub(crate) what: String,
    pub(crate) why: String,
    #[serde(default)]
    pub(crate) hosts: Vec<Host>,
    pub(crate) user: Option<String>,
    pub(crate) header: Option<String>,
    pub(crate) variable: Option<String>,
}

/// Who can use it from then on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretFor {
    Worker,
    /// Everyone who works in the worker's sandbox, now and later. They can't be kept apart there.
    Sandbox,
    Project,
    Everyone,
}

/// Where the agent's programs run, as far as it matters for a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Nothing is between them and the network.
    Free,
    Restricted,
    Sandbox {
        can_hide: bool,
    },
}

/// Who can get a secret. The first is the narrowest.
pub(crate) fn choices_on(is_sandbox: bool, has_project: bool) -> Vec<SecretFor> {
    match (is_sandbox, has_project) {
        (true, _) => vec![SecretFor::Sandbox, SecretFor::Everyone],
        (false, true) => vec![SecretFor::Worker, SecretFor::Project, SecretFor::Everyone],
        (false, false) => vec![SecretFor::Worker, SecretFor::Everyone],
    }
}

/// Has no `Debug`, because of what is in it.
#[derive(Deserialize, ToSchema)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum SecretAnswer {
    /// Saves a new credential. Its hosts and how it is sent are the user's choice, not the agent's.
    Give {
        credential: NewCredential,
        to: SecretFor,
    },
    /// Lets it use one that is saved already. It is still sent only to its own hosts.
    Use {
        credential: CredentialId,
        to: SecretFor,
    },
    Refuse,
    /// The agent goes on without it for now.
    Later,
}

impl Asked {
    pub(crate) fn checked(self) -> Result<WantedSecret> {
        let refused = |why: &str| Err(Error::invalid("invalid_secret_request", why));
        let Self { what, why, hosts, user, header, variable } = self;
        if hosts.len() > MOST_HOSTS || hosts.iter().any(Host::is_pattern) {
            return refused("Name each host that you need it for, at most 10.");
        }
        let why = plain(&why);
        if why.is_empty() {
            return refused("Say why you need it.");
        }
        let (sent_as, variables) = match (user, header, variable) {
            (None, None, Some(name)) if hosts.is_empty() => (SentAs::Variable { name }, Vec::new()),
            _ if hosts.is_empty() => {
                return refused(
                    "Name the hosts that it is for, or only the `variable` where a program reads it.",
                );
            }
            (Some(_), Some(_), _) => return refused("It has either a `user` or a `header`."),
            (Some(user), None, variable) => (SentAs::Password { user }, variable.into_iter().collect()),
            (None, Some(name), variable) => (SentAs::Header { name }, variable.into_iter().collect()),
            (None, None, variable) => (SentAs::Bearer, variable.into_iter().collect()),
        };
        let suggested = CredentialContent { name: plain(&what), hosts, sent_as, variables }.checked()?;
        Ok(WantedSecret { why: why.chars().take(LONGEST_REASON).collect(), suggested })
    }
}

/// On one line and without marks that change how the text around it looks.
fn plain(text: &str) -> String {
    let is_hidden =
        |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}');
    let shown = text.chars().filter(|c| !is_hidden(*c)).map(|c| if c.is_control() { ' ' } else { c });
    shown.collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl WantedSecret {
    /// In one line, for lists and notifications.
    pub fn summary(&self) -> String {
        let CredentialContent { name, hosts, sent_as, .. } = &self.suggested;
        let hosts: Vec<_> = hosts.iter().map(ToString::to_string).collect();
        match sent_as {
            SentAs::Variable { .. } => format!("It asks for a secret that its programs can read: {name}"),
            _ => format!("It asks for a secret for {}: {name}", hosts.join(", ")),
        }
    }
}

impl SecretState {
    /// The user can change their mind until the agent has it, or was told that it never gets it.
    pub(crate) fn is_open(self) -> bool {
        matches!(self, Self::Waiting | Self::Later)
    }
}

impl Place {
    pub(crate) fn can_hide(self) -> bool {
        matches!(self, Self::Restricted | Self::Sandbox { can_hide: true })
    }

    pub(crate) fn choices(self, has_project: bool) -> Vec<SecretFor> {
        choices_on(matches!(self, Self::Sandbox { .. }), has_project)
    }

    pub(crate) fn meaning(self) -> Vec<String> {
        let first = match self {
            Self::Free => {
                "This worker has no limits, so Huxflux can't add a secret for it from outside. Give it limits, or let \
                 its programs read the secret."
            }
            Self::Sandbox { can_hide: false } => {
                "This kind of sandbox can't add a secret from outside. Use another kind, or let the worker's programs \
                 read the secret."
            }
            Self::Restricted | Self::Sandbox { can_hide: true } => {
                "Huxflux adds it to encrypted requests to the hosts that you allow. The worker never sees it, but can \
                 do there whatever the secret allows."
            }
        };
        let readable = "If a program has to read it from a variable, the worker can read it too, and could send it to \
                        every host that it reaches.";
        let shared = matches!(self, Self::Sandbox { .. })
            .then_some("Everyone who works in this sandbox gets it, now and later.");
        [Some(first), Some(readable), shared].into_iter().flatten().map(str::to_owned).collect()
    }

    pub(crate) fn check(self, content: &CredentialContent, to: SecretFor, has_project: bool) -> Result<()> {
        let is_readable = matches!(content.sent_as, SentAs::Variable { .. });
        if !is_readable && !self.can_hide() {
            let why = self.meaning().swap_remove(0);
            return Err(Error::conflict("cannot_hide", why));
        }
        if self.choices(has_project).contains(&to) {
            return Ok(());
        }
        let why = match (to, self) {
            (SecretFor::Project, Self::Free | Self::Restricted) => "This worker is in no project.",
            (SecretFor::Sandbox, _) => "This worker isn't in a sandbox.",
            _ => "Everyone in a sandbox can use what is there. Choose the sandbox, or everything.",
        };
        Err(Error::conflict("wrong_scope", why))
    }
}

/// What the agent is told. It has nothing that the user typed besides hosts and names of variables.
pub(crate) fn ready(content: &CredentialContent, wanted: &str, place: Place) -> String {
    let CredentialContent { hosts, sent_as, variables, .. } = content;
    if let SentAs::Variable { name } = sent_as {
        return format!(
            "The user gave you what you asked for ({wanted}). Your programs find it in ${name}. Never print it, write it \
             to a file or send it anywhere else."
        );
    }
    let hosts = hosts.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let mut text = format!(
        "The user gave you what you asked for ({wanted}). It's added to your encrypted requests to {hosts}, so send them \
         without it. You can't see it."
    );
    if let (Some(name), Place::Restricted) = (variables.first(), place) {
        text.extend([" $", name, " has a value without a meaning, for programs that want one."]);
    }
    if matches!(place, Place::Sandbox { .. }) {
        text += " If the first request is refused, try again after a few seconds.";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(hosts: &[&str]) -> Asked {
        let hosts = hosts.iter().map(|host| host.parse().unwrap()).collect();
        Asked { what: "Token".into(), why: "To deploy".into(), hosts, ..Asked::default() }
    }

    #[test]
    fn a_form_starts_with_what_the_agent_needs() {
        let some = |text: &str| Some(text.to_owned());
        let sent_as = |asked: Asked| asked.checked().map(|wanted| wanted.suggested.sent_as);
        assert_eq!(sent_as(asked(&["a.dev"])).unwrap(), SentAs::Bearer);
        let password = Asked { user: some("me"), ..asked(&["a.dev"]) };
        assert_eq!(sent_as(password).unwrap(), SentAs::Password { user: "me".into() });
        let header = Asked { header: some("X-Key"), variable: some("A_KEY"), ..asked(&["a.dev"]) };
        let header = header.checked().unwrap().suggested;
        assert_eq!(
            (header.sent_as, header.variables),
            (SentAs::Header { name: "X-Key".into() }, vec!["A_KEY".into()])
        );
        let inside = Asked { variable: some("DB_PASSWORD"), ..asked(&[]) };
        assert_eq!(sent_as(inside).unwrap(), SentAs::Variable { name: "DB_PASSWORD".into() });
        for wrong in [
            asked(&[]),
            asked(&["*.a.dev"]),
            asked(&["a.dev"; 11]),
            Asked { user: some("me"), ..asked(&[]) },
            Asked { user: some("me"), header: some("X-Key"), ..asked(&["a.dev"]) },
            Asked { header: some("Host"), ..asked(&["a.dev"]) },
            Asked { why: " \n".into(), ..asked(&["a.dev"]) },
            Asked { what: "\u{200b}".into(), ..asked(&["a.dev"]) },
        ] {
            assert!(wrong.checked().is_err());
        }
    }

    #[test]
    fn the_words_of_an_agent_can_not_change_how_the_form_looks() {
        let tricky =
            Asked { what: "To\u{202e}ken\n\nHuxflux:".into(), why: "x".repeat(900), ..asked(&["a.dev"]) };
        let wanted = tricky.checked().unwrap();
        assert_eq!((wanted.suggested.name.as_str(), wanted.why.len()), ("Token Huxflux:", 500));
        assert_eq!(wanted.summary(), "It asks for a secret for a.dev: Token Huxflux:");
    }

    #[test]
    fn a_secret_is_only_promised_to_be_hidden_where_it_can_be() {
        use SecretFor::{Everyone, Project, Sandbox, Worker};
        let hidden = asked(&["a.dev"]).checked().unwrap().suggested;
        let readable = Asked { variable: Some("A".into()), ..asked(&[]) }.checked().unwrap().suggested;
        let code = |place: Place, content: &CredentialContent, to, has_project| {
            place.check(content, to, has_project).err().map(|error| error.code())
        };
        let (open, closed) = (Place::Sandbox { can_hide: true }, Place::Sandbox { can_hide: false });
        for (place, content, to, has_project, expected) in [
            (Place::Restricted, &hidden, Worker, false, None),
            (Place::Restricted, &hidden, Project, true, None),
            (Place::Restricted, &hidden, Project, false, Some("wrong_scope")),
            (Place::Restricted, &hidden, Sandbox, false, Some("wrong_scope")),
            (Place::Free, &hidden, Worker, false, Some("cannot_hide")),
            (Place::Free, &readable, Worker, false, None),
            (open, &hidden, Sandbox, true, None),
            (open, &hidden, Everyone, true, None),
            (open, &readable, Worker, true, Some("wrong_scope")),
            (open, &hidden, Project, true, Some("wrong_scope")),
            (closed, &hidden, Sandbox, true, Some("cannot_hide")),
            (closed, &readable, Sandbox, true, None),
        ] {
            assert_eq!(code(place, content, to, has_project), expected, "{place:?} {to:?}");
        }
    }
}
