use std::time::Duration;

use huxflux_kernel::{NotificationId, Result};
use huxflux_notifications::{Address, Content, Failure, Way};
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
    transport::smtp::{
        Error,
        authentication::Credentials,
        client::{Certificate, Tls, TlsParameters},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::timeout;

use crate::push_sender::invalid;

/// For everything together, and shorter than what the hub allows.
const LONGEST: Duration = Duration::from_secs(7);
const MOST_REASON: usize = 200;

/// Sends emails through the user's own mail account.
pub struct Email {
    /// Trusted besides those of the system.
    certificates: Vec<Certificate>,
}

/// Always with encryption, because the password goes over the same connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Security {
    /// From the first byte on.
    Tls,
    /// Asked for before anything else is said.
    Starttls,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    host: String,
    port: Option<u16>,
    security: Option<Security>,
    user: String,
    password: String,
    from: Option<Mailbox>,
    to: Mailbox,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    host: String,
    port: u16,
    security: Security,
    user: String,
    password: String,
    from: Mailbox,
    to: Mailbox,
}

impl Email {
    /// `certificates` are in PEM, for a mail server that the system doesn't trust by itself.
    pub fn new(certificates: &[&str]) -> Result<Self> {
        let certificates = certificates.iter().map(|one| Certificate::from_pem(one.as_bytes()));
        Ok(Self { certificates: certificates.collect::<Result<_, _>>()? })
    }

    fn transport(&self, saved: &Saved) -> Result<AsyncSmtpTransport<Tokio1Executor>, Error> {
        let mut trusted = TlsParameters::builder(saved.host.clone());
        for certificate in &self.certificates {
            trusted = trusted.add_root_certificate(certificate.clone());
        }
        let trusted = trusted.build_rustls()?;
        let tls = match saved.security {
            Security::Tls => Tls::Wrapper(trusted),
            Security::Starttls => Tls::Required(trusted),
        };
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&saved.host)
            .port(saved.port)
            .tls(tls)
            .credentials(Credentials::new(saved.user.clone(), saved.password.clone()))
            .timeout(Some(LONGEST));
        Ok(transport.build())
    }
}

/// `None` for taking back, which emails can't do.
fn message(saved: &Saved, id: NotificationId, content: &Content) -> Option<Result<Message>> {
    let Content::Show { title, text, count, notices, .. } = content else { return None };
    let mut lines = vec![text.clone()];
    if *count > 1 {
        lines = notices.iter().map(|notice| format!("{}\n{}\n", notice.title, notice.text)).collect();
        if *count > notices.len() {
            lines.push(format!("And {} more.", count - notices.len()));
        }
    }
    let subject: String = title.chars().map(|one| if one.is_control() { ' ' } else { one }).collect();
    let message = Message::builder()
        .from(saved.from.clone())
        .to(saved.to.clone())
        .subject(subject)
        // The same when it is tried again, so a mail program shows it once.
        .message_id(Some(format!("<{id}@huxflux.invalid>")))
        .header(ContentType::TEXT_PLAIN)
        .body(lines.join("\n"));
    Some(message.map_err(huxflux_kernel::Error::internal))
}

fn judge(error: &Error) -> Failure {
    // Without the password, which no mail server repeats and the library never adds.
    let message = format!("The email could not be sent: {error}.").chars().take(MOST_REASON).collect();
    if error.is_permanent() || error.is_client() {
        Failure::Refused { message }
    } else {
        Failure::Later { message, after_ms: None }
    }
}

#[async_trait::async_trait]
impl Way for Email {
    fn name(&self) -> &'static str {
        "email"
    }

    fn is_for_apps(&self) -> bool {
        false
    }

    fn accept(&self, address: Value) -> Result<Address> {
        // Without what was wrong, because that can repeat the password.
        let needs = "An email needs `host`, `user`, `password` and `to`, and can have `port`, `security` \
                     (`tls` or `starttls`) and `from`.";
        let given = Given::deserialize(address).map_err(|_| invalid(needs))?;
        let Given { host, port, security, user, password, from, to } = given;
        let is_name = !host.is_empty() && !host.contains([' ', '/', '@', ':']);
        if !is_name || user.is_empty() || password.is_empty() {
            return Err(invalid(needs));
        }
        let security = security.unwrap_or(if matches!(port, None | Some(465)) {
            Security::Tls
        } else {
            Security::Starttls
        });
        let port = port.unwrap_or(if security == Security::Tls { 465 } else { 587 });
        let from = match from {
            Some(from) => from,
            None => user
                .parse()
                .map_err(|_| invalid("Give `from`, because the user name is no email address."))?,
        };
        let saved = Saved { host, port, security, user, password, from, to };
        Ok(Address { saved: serde_json::to_value(saved)?, secret: None })
    }

    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let damaged = || Failure::Refused { message: "The saved address is damaged.".into() };
        let saved = Saved::deserialize(address).map_err(|_| damaged())?;
        let Some(message) = message(&saved, id, content) else { return Ok(()) };
        let message = message.map_err(|_| damaged())?;
        let transport = self.transport(&saved).map_err(|error| judge(&error))?;
        match timeout(LONGEST, transport.send(message)).await {
            Ok(sent) => sent.map(drop).map_err(|error| judge(&error)),
            Err(_) => Err(Failure::Later {
                message: "The mail server didn't answer in time.".into(),
                after_ms: None,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn accepted(more: &Value) -> Result<Value> {
        let mut address = json!({ "host": "mail.example.com", "user": "me@example.com", "password": "planted", "to": "you@example.com" });
        for (name, value) in more.as_object().unwrap() {
            address[name] = value.clone();
        }
        Ok(Email::new(&[])?.accept(address)?.saved)
    }

    #[test]
    fn the_port_says_how_it_is_encrypted_unless_the_user_does() {
        for (given, port, security) in [
            (json!({}), 465, "tls"),
            (json!({ "port": 587 }), 587, "starttls"),
            (json!({ "port": 2525 }), 2525, "starttls"),
            (json!({ "port": 2525, "security": "tls" }), 2525, "tls"),
            (json!({ "security": "starttls" }), 587, "starttls"),
        ] {
            let saved = accepted(&given).unwrap();
            assert_eq!((&saved["port"], &saved["security"]), (&json!(port), &json!(security)), "{given}");
            assert_eq!(saved["from"], "me@example.com");
        }
    }

    #[test]
    fn mistakes_are_refused_without_repeating_the_password() {
        for given in [
            json!({ "host": "" }),
            json!({ "host": "a b" }),
            json!({ "host": "smtp://a" }),
            json!({ "to": "nobody" }),
            json!({ "to": "a@b.dev\r\nBcc: c@d.dev" }),
            json!({ "password": "" }),
            json!({ "password": 7 }),
            json!({ "security": "none" }),
            json!({ "user": "me" }),
            json!({ "pasword": "planted" }),
        ] {
            let error = accepted(&given).unwrap_err();
            assert_eq!(error.code(), "invalid_address", "{given}");
            assert!(!error.to_string().contains("planted"));
        }
    }
}
