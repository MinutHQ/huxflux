use huxflux_commonartifacts::{BadAddress, Code};
use huxflux_kernel::{Error, ErrorKind};

/// Why something with another server didn't work.
#[derive(Debug)]
pub(crate) enum Trouble {
    /// The server said no.
    Refused(Code),
    /// It can't be reached, or has a problem of its own. Later it may work.
    Unavailable,
    /// It doesn't follow the protocol. What is wrong is only for people.
    Broken(&'static str),
    /// Something in this hub.
    Here(Error),
}

pub(crate) type Outcome<T> = Result<T, Trouble>;

impl Trouble {
    pub(crate) fn is(&self, code: Code) -> bool {
        matches!(self, Self::Refused(known) if *known == code)
    }

    /// The person has no access anymore, or it was deleted.
    pub(crate) fn is_lost(&self) -> bool {
        self.is(Code::NotFound) || self.is(Code::Gone) || self.is(Code::NotAllowed)
    }
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::Here(error)
    }
}

impl From<BadAddress> for Trouble {
    fn from(problem: BadAddress) -> Self {
        Self::Here(Error::invalid("invalid_address", problem.to_string()))
    }
}

/// The codes are those of the protocol, so that an app can pass them on to a page. The server's own text isn't
/// passed on, because an agent could read it.
impl From<Trouble> for Error {
    fn from(trouble: Trouble) -> Self {
        let new = |kind, code, text: &str| Self::new(kind, code, text);
        match trouble {
            Trouble::Here(error) => error,
            Trouble::Unavailable => {
                new(ErrorKind::Conflict, "unavailable", "The other server can't be reached at the moment.")
            }
            Trouble::Broken(what) => {
                new(ErrorKind::Conflict, "broken_answer", &format!("The other server has a problem: {what}"))
            }
            Trouble::Refused(code) => match code {
                Code::Invalid | Code::InvalidRange => {
                    new(ErrorKind::Invalid, "invalid", "The other server doesn't accept this content.")
                }
                // Not as if the app itself had to sign in to this hub.
                Code::NotSignedIn => {
                    new(ErrorKind::Conflict, "not_signed_in", "Sign in to the other server again.")
                }
                Code::NotAllowed => {
                    new(ErrorKind::Denied, "not_allowed", "The other server doesn't allow this.")
                }
                Code::NotFound => {
                    new(ErrorKind::NotFound, "not_found", "It doesn't exist there, or you can't see it.")
                }
                Code::Conflict => new(
                    ErrorKind::Conflict,
                    "conflict",
                    "Someone was faster there. Get the newest state first.",
                ),
                Code::MissingFiles => {
                    new(ErrorKind::Conflict, "missing_files", "The other server doesn't have all files yet.")
                }
                Code::Gone => new(ErrorKind::NotFound, "gone", "It was deleted there."),
                Code::TooLarge => {
                    new(ErrorKind::Invalid, "too_large", "This is more than the other server accepts.")
                }
                Code::RateLimited => {
                    new(ErrorKind::Limited, "rate_limited", "The other server asks for a break.")
                }
                Code::Internal => new(ErrorKind::Conflict, "unavailable", "The other server has a problem."),
            },
        }
    }
}
