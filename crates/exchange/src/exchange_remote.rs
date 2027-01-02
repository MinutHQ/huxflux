use std::time::Duration;

use huxflux_commonartifacts::{
    AGENT_HEADER, Audience, Code, Description, Refusal, VERSION, WELL_KNOWN, api_address,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{Method, RequestBuilder, Response, header::IF_MATCH};
use serde::{Serialize, de::DeserializeOwned};
use url::Url;

use crate::{
    exchange_network::Network,
    exchange_trouble::{Outcome, Trouble},
};

/// More than a page of the longest comments.
const MOST_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const LONGEST: Duration = Duration::from_secs(20);

/// For whom a request is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum For {
    Person,
    /// With its name.
    Agent(String),
}

/// Another server, as the user connected it.
#[derive(Clone)]
pub(crate) struct Remote {
    pub(crate) network: Network,
    /// As the user entered it.
    pub(crate) server: Url,
    pub(crate) api: Url,
    pub(crate) token: String,
}

/// What a request has besides its address.
#[derive(Clone, Debug, Default)]
pub(crate) struct Extra {
    pub(crate) query: Vec<(&'static str, String)>,
    pub(crate) key: Option<String>,
    /// The state that is changed.
    pub(crate) rev: Option<u64>,
    /// How long the other server takes on purpose.
    pub(crate) wait: Duration,
}

pub(crate) async fn describe(network: &Network, server: &Url) -> Outcome<(Description, Url)> {
    let address = server.join(WELL_KNOWN).map_err(|_| Trouble::Broken("its address is wrong."))?;
    let request = network.to(server).get(address).timeout(LONGEST);
    let about: Description = read(answer(request).await?).await.map_err(|trouble| match trouble {
        Trouble::Refused(..) | Trouble::Broken(_) => {
            Trouble::Broken("nothing for artifacts is at this address.")
        }
        other => other,
    })?;
    if !about.versions.contains(&VERSION) {
        return Err(Trouble::Broken("it needs a newer version of this hub."));
    }
    let api = api_address(server, &about.api)?;
    Ok((about, api))
}

impl Remote {
    /// `path` has the parts of the address, which can come from the other server.
    pub(crate) fn address(&self, path: &[&str]) -> Outcome<Url> {
        let mut address = self.api.clone();
        let wrong = || Trouble::Broken("it has an ID that can't be asked for.");
        if path.iter().any(|part| part.is_empty() || matches!(*part, "." | "..") || part.len() > 500) {
            return Err(wrong());
        }
        address.path_segments_mut().map_err(|()| wrong())?.pop_if_empty().extend(path);
        Ok(address)
    }

    pub(crate) fn request(&self, method: Method, address: Url, who: &For) -> RequestBuilder {
        let request = self.network.to(&address).request(method, address).bearer_auth(&self.token);
        match who {
            For::Person => request.header(Audience::HEADER, Audience::Person.as_str()),
            For::Agent(name) => request
                .header(Audience::HEADER, Audience::Agent.as_str())
                .header(AGENT_HEADER, utf8_percent_encode(name, NON_ALPHANUMERIC).to_string()),
        }
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &[&str], who: &For) -> Outcome<T> {
        read(answer(self.request(Method::GET, self.address(path)?, who).timeout(LONGEST)).await?).await
    }

    /// `content` is sent as JSON, if there is any.
    pub(crate) async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        who: &For,
        content: Option<&(impl Serialize + Sync)>,
        extra: Extra,
    ) -> Outcome<T> {
        read(self.ask(method, path, who, content, extra).await?).await
    }

    pub(crate) async fn ask(
        &self,
        method: Method,
        path: &[&str],
        who: &For,
        content: Option<&(impl Serialize + Sync)>,
        extra: Extra,
    ) -> Outcome<Response> {
        let mut address = self.address(path)?;
        if !extra.query.is_empty() {
            address.query_pairs_mut().extend_pairs(&extra.query);
        }
        let mut request = self.request(method, address, who).timeout(LONGEST + extra.wait);
        if let Some(content) = content {
            request = request.json(content);
        }
        if let Some(key) = extra.key {
            request = request.header("Idempotency-Key", key);
        }
        if let Some(rev) = extra.rev {
            request = request.header(IF_MATCH, format!("\"{rev}\""));
        }
        answer(request).await
    }
}

/// Sends it. Only a success is an answer.
pub(crate) async fn answer(request: RequestBuilder) -> Outcome<Response> {
    let response = request.send().await.map_err(|error| {
        // Without the address, which can have an ID that is secret.
        tracing::info!("another server can't be reached: {}", error.without_url());
        Trouble::Unavailable
    })?;
    judged(response).await
}

pub(crate) async fn judged(response: Response) -> Outcome<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status.is_redirection() {
        return Err(Trouble::Broken("it sends this hub somewhere else."));
    }
    let refusal = limited(response).await.ok().and_then(|text| serde_json::from_slice::<Refusal>(&text).ok());
    let code = Code::read(status.as_u16(), refusal.as_ref().map(|refusal| refusal.code.as_str()));
    let Some(code) = code.filter(|code| *code != Code::Internal) else { return Err(Trouble::Unavailable) };
    Err(Trouble::Refused(code))
}

/// The whole answer, unless it is too large.
pub(crate) async fn limited(mut response: Response) -> Outcome<Vec<u8>> {
    let mut text = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|_| Trouble::Unavailable)? {
        if text.len() + piece.len() > MOST_BYTES {
            return Err(Trouble::Broken("its answer is too large."));
        }
        text.extend_from_slice(&piece);
    }
    Ok(text)
}

pub(crate) async fn read<T: DeserializeOwned>(response: Response) -> Outcome<T> {
    let text = limited(response).await?;
    let text = if text.is_empty() { b"null".as_slice() } else { &text };
    serde_json::from_slice(text).map_err(|_| Trouble::Broken("its answer has another form."))
}
