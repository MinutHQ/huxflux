use huxflux_commonartifacts::{AGENT_HEADER, Audience, Description, VERSION, WELL_KNOWN, api_address};
use huxflux_outbound::{LONGEST, Network, Outcome, Trouble, answer, read};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{Method, RequestBuilder, Response};
use serde::{Serialize, de::DeserializeOwned};
use url::Url;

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
        let mut request = self.request(method, address, who).timeout(LONGEST);
        if let Some(content) = content {
            request = request.json(content);
        }
        if let Some(key) = extra.key {
            request = request.header("Idempotency-Key", key);
        }
        answer(request).await
    }
}
