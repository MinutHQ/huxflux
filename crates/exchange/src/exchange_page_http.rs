//! What a page asks the app around it, which passes it on.

use std::time::{Duration, Instant};

use axum::{Extension, Json, body::Bytes};
use huxflux_artifacts::RecordChange;
use huxflux_kernel::{ArtifactId, Error, ErrorKind, Result};
use huxflux_policy::Caller;
use huxflux_web::{Failed, Id, Web};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json, to_value};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    exchange_news::Since,
    exchange_records::{Asks, Place},
    exchange_refused::Refused,
    exchange_servers::Exchange,
    exchange_trouble::{Outcome, Trouble},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(page_asks))
}

/// What the page asks. Nothing in it says which artifact it is for, or that the user agrees: the app knows that.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum PageAsks {
    /// What the user may do, and the ID that they have in this artifact.
    Start {},
    List {
        collection: String,
        cursor: Option<String>,
    },
    /// Everything since `after`. It waits up to 20 seconds for something.
    Changes {
        collection: String,
        after: String,
        #[serde(default)]
        wait: u16,
    },
    Add {
        collection: String,
        key: String,
        value: Value,
    },
    Change {
        collection: String,
        id: String,
        rev: u64,
        value: Value,
    },
    Remove {
        collection: String,
        id: String,
    },
}

/// For the page, as it is. Has one of both.
#[derive(Debug, Serialize, ToSchema)]
struct PageAnswer {
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<PageError>,
}

#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
struct PageError {
    /// One of the protocol, or `unavailable`.
    code: String,
    message: String,
}

/// Answer what the page of an artifact asks, here or at its home elsewhere.
///
/// Before the first change, the app asks the user. Read "Pages that save something" in the guide first.
#[utoipa::path(post, path = "/v1/artifacts/{id}/data", tag = "artifacts", params(("id" = ArtifactId, Path)),
    request_body = PageAsks, responses((status = 200, body = PageAnswer)))]
async fn page_asks(
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    asked: Bytes,
) -> Result<Json<PageAnswer>, Failed> {
    caller.require_user()?;
    let answer = match serde_json::from_slice(&asked) {
        Ok(asked) => exchange.answer_page(id, asked).await,
        Err(error) => Err(Error::invalid("invalid", error.to_string()).into()),
    };
    Ok(Json(match answer {
        Ok(result) => PageAnswer { result: Some(result), error: None },
        Err(trouble) => PageAnswer { result: None, error: Some(told(trouble)) },
    }))
}

impl Exchange {
    async fn answer_page(&self, artifact: ArtifactId, asked: PageAsks) -> Outcome<Value> {
        let (asks, place) = (Asks::USER, |collection| Place { artifact, collection });
        let is_change =
            matches!(asked, PageAsks::Add { .. } | PageAsks::Change { .. } | PageAsks::Remove { .. });
        if is_change && !self.pace.allows(artifact, Instant::now()) {
            return Err(Error::new(
                ErrorKind::Limited,
                "too_many_changes",
                "This page saves too much at once.",
            )
            .into());
        }
        let found = match asked {
            PageAsks::Start {} => to_value(self.start_page(artifact).await?),
            PageAsks::List { collection, cursor } => {
                to_value(self.list_records(&asks, place(collection), cursor).await?)
            }
            PageAsks::Changes { collection, after, wait } => {
                let since = Since { after, wait: Duration::from_secs(wait.into()) };
                to_value(self.record_news(&asks, &place(collection), since).await?)
            }
            PageAsks::Add { collection, key, value } => {
                to_value(self.add_record(&asks, place(collection), value, key).await?)
            }
            PageAsks::Change { collection, id: record, rev, value } => {
                let change = RecordChange { record, rev, value };
                to_value(self.change_record(&asks, place(collection), change).await?)
            }
            PageAsks::Remove { collection, id } => {
                self.remove_record(&asks, place(collection), id).await?;
                Ok(json!({}))
            }
        };
        Ok(found.map_err(Error::from)?)
    }
}

/// In the words of the protocol, which the page knows.
fn told(trouble: Trouble) -> PageError {
    let code = match &trouble {
        Trouble::Refused(code) => Some(code.as_str().to_owned()),
        Trouble::Unavailable | Trouble::Broken(_) => Some("unavailable".into()),
        Trouble::Here(_) => None,
    };
    let error = Error::from(trouble);
    let message = error.message().to_owned();
    let code = code.unwrap_or_else(|| {
        let Refused(refusal) = error.into();
        refusal.code.as_str().into()
    });
    PageError { code, message }
}

#[cfg(test)]
mod tests {
    use huxflux_commonartifacts::Code;

    use super::*;

    #[test]
    fn a_page_hears_the_codes_of_the_protocol_wherever_the_home_is() {
        let code = |trouble| told(trouble).code;
        assert_eq!(code(Trouble::Refused(Code::Gone)), "gone");
        assert_eq!(code(Trouble::Unavailable), "unavailable");
        assert_eq!(code(Error::not_found("changes_forgotten", "").into()), "gone");
        assert_eq!(code(Error::conflict("one_per_person", "").into()), "conflict");
        assert_eq!(code(Error::internal(std::io::Error::other("x")).into()), "internal");
    }

    #[test]
    fn a_page_can_not_say_which_artifact_or_that_the_user_agrees() {
        for more in [r#""artifact":"b""#, r#""agreed":true"#, r#""id":"b""#] {
            let asked = format!(r#"{{"do":"add","collection":"a","key":"k","value":1,{more}}}"#);
            assert!(serde_json::from_str::<PageAsks>(&asked).is_err(), "{more}");
        }
        for wrong in [r#"{"do":"ask"}"#, r#"{"do":"add","collection":"a","key":"k"}"#, "[]", ""] {
            assert!(serde_json::from_str::<PageAsks>(wrong).is_err(), "{wrong}");
        }
    }
}
