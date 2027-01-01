use axum::{
    body::Bytes,
    extract::{FromRequest, Request},
};
use huxflux_kernel::{Error, Result};
use huxflux_store::Tx;
use rusqlite::{OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Failed;

const MAX_KEY: usize = 200;

/// Who sent the request. Set by whoever checked the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender(pub String);

/// A request that changes something. With an `Idempotency-Key`, sending it again is safe.
#[derive(Clone, Debug)]
pub struct Command {
    sender: Option<Sender>,
    key: Option<String>,
    /// Tells apart two different commands with the same key.
    fingerprint: String,
}

/// A command with content.
#[derive(Clone, Debug)]
pub struct Body<T>(pub T, pub Command);

async fn receive<S: Send + Sync>(request: Request, state: &S) -> Result<(Command, Bytes), Failed> {
    let key = match request.headers().get("idempotency-key").map(|key| key.to_str()) {
        None => None,
        Some(Ok(key)) if !key.is_empty() && key.len() <= MAX_KEY => Some(key.to_owned()),
        Some(_) => {
            let text = format!("Use an Idempotency-Key of 1 to {MAX_KEY} plain characters.");
            return Err(Error::invalid("invalid_key", text).into());
        }
    };
    let sender = request.extensions().get::<Sender>().cloned();
    let mut hash = Sha256::new();
    // Without the host, which only some ways to the hub have here.
    let path = request.uri().path_and_query().map_or("", |path| path.as_str());
    hash.update(format!("{} {path}\n", request.method()));
    let bytes = Bytes::from_request(request, state)
        .await
        .map_err(|rejection| Error::invalid("invalid_body", rejection.body_text()))?;
    hash.update(&bytes);
    let fingerprint = hash.finalize().iter().fold(String::new(), |text, byte| text + &format!("{byte:02x}"));
    Ok((Command { sender, key, fingerprint }, bytes))
}

impl<S: Send + Sync> FromRequest<S> for Command {
    type Rejection = Failed;

    async fn from_request(request: Request, state: &S) -> Result<Self, Failed> {
        Ok(receive(request, state).await?.0)
    }
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Failed;

    async fn from_request(request: Request, state: &S) -> Result<Self, Failed> {
        let (command, bytes) = receive(request, state).await?;
        let content = serde_json::from_slice(&bytes)
            .map_err(|error| Error::invalid("invalid_body", format!("The content is wrong: {error}")))?;
        Ok(Self(content, command))
    }
}

/// A command with something secret in it. An error never repeats what was sent.
pub struct Private<T>(pub T, pub Command);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Private<T> {
    type Rejection = Failed;

    async fn from_request(request: Request, state: &S) -> Result<Self, Failed> {
        let (command, bytes) = receive(request, state).await?;
        let content = serde_json::from_slice(&bytes).map_err(|_| {
            Error::invalid(
                "invalid_body",
                "The content is wrong. Details are left out, because it can be secret.",
            )
        })?;
        Ok(Self(content, command))
    }
}

/// Saves the reply in the same transaction as the change, so a crash can't separate them.
pub(crate) fn once<T: Serialize>(
    tx: &mut Tx<'_>,
    command: &Command,
    work: impl FnOnce(&mut Tx<'_>) -> Result<T>,
) -> Result<Value> {
    let (Some(Sender(sender)), Some(key)) = (&command.sender, &command.key) else {
        return Ok(serde_json::to_value(work(tx)?)?);
    };
    let sql = "SELECT fingerprint = mark(?3), reply FROM web_replies WHERE sender = ?1 AND key = ?2";
    let earlier: Option<(bool, String)> = tx
        .connection()
        .prepare_cached(sql)?
        .query_row([sender, key, &command.fingerprint], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    if let Some((is_same, reply)) = earlier {
        return if is_same {
            Ok(serde_json::from_str(&reply)?)
        } else {
            Err(Error::conflict("key_reused", "Another request was sent with this Idempotency-Key."))
        };
    }
    let reply = serde_json::to_value(work(tx)?)?;
    tx.connection().execute(
        "INSERT INTO web_replies (sender, key, fingerprint, reply, at_ms) VALUES (?1, ?2, mark(?3), ?4, ?5)",
        params![sender, key, command.fingerprint, reply.to_string(), tx.now().as_millisecond()],
    )?;
    Ok(reply)
}

/// After this, sending one of those commands again carries it out again.
pub fn forget_replies(tx: &mut Tx<'_>, before_ms: i64) -> Result<usize> {
    Ok(tx.connection().execute("DELETE FROM web_replies WHERE at_ms < ?1", [before_ms])?)
}
