use std::{collections::BTreeMap, time::Duration};

use huxflux_decisions::{Access, Answer, Decider, DeciderInfo, Question};
use huxflux_kernel::{Error, Result};
use reqwest::{Client, StatusCode, redirect::Policy};
use serde::Deserialize;
use serde_json::json;
use url::Url;

const HOSTED: &str = "https://api.typesafe.ai";
const HOSTED_MODEL: &str = "jev-latest";
const LONGEST: Duration = Duration::from_secs(6);
/// An answer is a few numbers. More than this is something else.
const MOST_BYTES: u64 = 1024 * 1024;
/// The name of the only question in a request.
const QUESTION: &str = "decision";

pub struct Jev {
    client: Client,
    info: DeciderInfo,
    /// Missing if the user gives it.
    address: Option<Url>,
}

#[derive(Deserialize)]
struct Reply {
    answers: BTreeMap<String, Answered>,
}

#[derive(Deserialize)]
struct Answered {
    probabilities: Answer,
}

impl Jev {
    pub fn hosted() -> Result<Self> {
        Self::hosted_at(HOSTED.parse()?)
    }

    /// For tests.
    pub fn hosted_at(address: Url) -> Result<Self> {
        let info = DeciderInfo { id: "jev", name: "Jev", needs_address: false, needs_key: true };
        Ok(Self { client: client()?, info, address: Some(address) })
    }

    /// The user's own Kev.
    pub fn own() -> Result<Self> {
        let info = DeciderInfo { id: "kev", name: "Kev", needs_address: true, needs_key: false };
        Ok(Self { client: client()?, info, address: None })
    }
}

fn client() -> Result<Client> {
    // A redirect would take the text to an address that the user didn't choose.
    let client = Client::builder().timeout(LONGEST).redirect(Policy::none()).user_agent("huxflux");
    client.build().map_err(Error::internal)
}

fn endpoint(base: &Url) -> Option<Url> {
    let mut url = base.clone();
    url.path_segments_mut().ok()?.pop_if_empty().extend(["v1", "systemone"]);
    Some(url)
}

#[async_trait::async_trait]
impl Decider for Jev {
    fn describe(&self) -> DeciderInfo {
        self.info
    }

    async fn decide(&self, access: &Access, question: &Question) -> Result<Answer, String> {
        let base = self.address.as_ref().or(access.address.as_ref());
        let url = base.and_then(endpoint).ok_or("Its address is missing.")?;
        let options: BTreeMap<_, _> =
            question.options.iter().map(|option| (&option.name, &option.description)).collect();
        let asked = json!({ "type": "choice", "instructions": question.question, "criteria": options });
        let mut body = json!({ "state": question.text, "questions": { QUESTION: asked } });
        let default = self.info.needs_key.then_some(HOSTED_MODEL);
        if let (Some(model), Some(body)) = (access.model.as_deref().or(default), body.as_object_mut()) {
            body.insert("model".into(), model.into());
        }
        let mut request = self.client.post(url).json(&body);
        if let Some(key) = &access.key {
            request = request.bearer_auth(key.reveal());
        }
        let response = request.send().await.map_err(unreachable)?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err("It refused the key.".into()),
            StatusCode::TOO_MANY_REQUESTS => return Err("Its limit is reached for now.".into()),
            status => return Err(format!("It answered {status}.")),
        }
        if response.content_length().is_some_and(|length| length > MOST_BYTES) {
            return Err("Its answer is too long.".into());
        }
        let reply: Reply = response.json().await.map_err(|error| {
            if error.is_decode() {
                "It answered in another form than expected.".into()
            } else {
                unreachable(error)
            }
        })?;
        let answered = reply.answers.into_iter().find(|(name, _)| name == QUESTION);
        Ok(answered.ok_or("It didn't answer the question.")?.1.probabilities)
    }
}

/// Without the address, which can have a password in it.
fn unreachable(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return "It took too long to answer.".into();
    }
    format!("It can't be reached: {}", error.without_url())
}
