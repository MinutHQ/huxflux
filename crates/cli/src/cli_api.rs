use std::{io::ErrorKind, time::Duration};

use anyhow::{Context, bail};
use huxflux_hub::local_token_file;
use huxflux_kernel::is_this_computer;
use reqwest::{Client, Method, RequestBuilder, Response, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

use crate::cli_settings::{Device, Settings};

const PATIENCE: Duration = Duration::from_secs(10);

/// The hub's API, as any other client uses it.
#[derive(Clone, Debug)]
pub(crate) struct HubApi {
    http: Client,
    hub: Url,
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Created {
    code: String,
}

#[derive(Deserialize)]
struct CreatedLink {
    link: String,
}

#[derive(Deserialize)]
struct Snapshot<T> {
    data: T,
}

#[derive(Deserialize)]
pub(crate) struct Remote {
    pub(crate) state: String,
    pub(crate) problem: Option<String>,
    pub(crate) account: Option<String>,
    pub(crate) outside: Outside,
}

/// The web address for agents outside.
#[derive(Deserialize)]
pub(crate) struct Outside {
    pub(crate) state: String,
    pub(crate) address: Option<String>,
    pub(crate) problem: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct RelaySignIn {
    pub(crate) address: String,
    pub(crate) code: String,
}

#[derive(Debug, Deserialize)]
struct Paired {
    token: String,
}

#[derive(Debug, Deserialize)]
struct Problem {
    error: ProblemDetails,
}

#[derive(Debug, Deserialize)]
struct ProblemDetails {
    message: String,
}

pub(crate) fn http_client(hub: &Url) -> reqwest::Result<Client> {
    // A redirect could send a token to another address.
    let mut http = Client::builder().connect_timeout(PATIENCE).redirect(Policy::none());
    if is_this_computer(hub) {
        http = http.no_proxy();
    }
    http.build()
}

impl HubApi {
    pub(crate) fn new(hub: Url) -> anyhow::Result<Self> {
        Ok(Self { http: http_client(&hub)?, hub, token: None })
    }

    /// With the token that the hub made for this computer.
    pub(crate) async fn on_this_computer(settings: &Settings) -> anyhow::Result<Self> {
        if !is_this_computer(&settings.hub) {
            bail!("The hub is on another computer. Create a pairing code there and use it here with --code.");
        }
        let api = Self::new(settings.hub.clone())?;
        // Answered only once the token is saved.
        api.request(Method::GET, "v1/health")
            .timeout(PATIENCE)
            .send()
            .await
            .context("the hub can't be reached")?;
        let path = local_token_file(&settings.hub().home);
        let token = match tokio::fs::read_to_string(&path).await {
            Ok(token) => token.trim().to_owned(),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                bail!("This hub uses another folder. Use the same --home, or a pairing code with --code.")
            }
            Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
        };
        Ok(Self { token: Some(token), ..api })
    }

    pub(crate) async fn create_code(&self, device: Device) -> anyhow::Result<String> {
        let device = match device {
            Device::Machine => "machine",
            Device::Client => "client",
        };
        let created: Created = self.post("v1/pairing-codes", &json!({ "device": device })).await?;
        Ok(created.code)
    }

    /// Returns the machine's token.
    pub(crate) async fn pair_machine(&self, code: &str, name: &str) -> anyhow::Result<String> {
        let paired: Paired = self.post("v1/machines/pair", &json!({ "code": code, "name": name })).await?;
        Ok(paired.token)
    }

    /// A link that adds an app from anywhere.
    pub(crate) async fn create_link(&self) -> anyhow::Result<String> {
        let created: CreatedLink = self.post("v1/remote/links", &json!({})).await?;
        Ok(created.link)
    }

    pub(crate) async fn use_relay(&self, relay: Option<String>) -> anyhow::Result<()> {
        self.send("v1/remote", &json!({ "relay": relay })).await.map(drop)
    }

    pub(crate) async fn set_outside(&self, on: bool, issuer: Option<Url>) -> anyhow::Result<()> {
        self.send("v1/remote/outside", &json!({ "on": on, "issuer": issuer })).await.map(drop)
    }

    /// Whether the hub can be reached through its relay.
    pub(crate) async fn remote(&self) -> anyhow::Result<Remote> {
        self.snapshot("v1/remote").await
    }

    pub(crate) async fn sign_in(&self) -> anyhow::Result<RelaySignIn> {
        self.post("v1/remote/sign-in", &json!({})).await
    }

    pub(crate) async fn snapshot<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        let Snapshot { data } = self.get(path, &[], PATIENCE).await?;
        Ok(data)
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        patience: Duration,
    ) -> anyhow::Result<T> {
        let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();
        let request = self.request(Method::GET, &format!("{path}?{query}")).timeout(patience);
        Ok(self.answered(request).await?.json().await?)
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, content: &Value) -> anyhow::Result<T> {
        Ok(self.send(path, content).await?.json().await?)
    }

    pub(crate) async fn send(&self, path: &str, content: &Value) -> anyhow::Result<Response> {
        self.answered(self.request(Method::POST, path).timeout(PATIENCE).json(content)).await
    }

    async fn answered(&self, mut request: RequestBuilder) -> anyhow::Result<Response> {
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.context("the hub can't be reached")?;
        if !response.status().is_success() {
            bail!(explain(response).await);
        }
        Ok(response)
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}/{path}", self.hub.as_str().trim_end_matches('/')))
    }
}

pub(crate) async fn explain(response: Response) -> String {
    let status = response.status();
    match response.json::<Problem>().await {
        Ok(problem) => problem.error.message,
        Err(_) => format!("The hub answered with {status}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_may_be_below_another_address() {
        let api = HubApi::new("https://example.com/huxflux/".parse().unwrap()).unwrap();
        let request = api.request(Method::GET, "v1/runner").build().unwrap();
        assert_eq!(request.url().as_str(), "https://example.com/huxflux/v1/runner");
    }

    #[tokio::test]
    async fn the_token_for_this_computer_is_not_sent_to_another() {
        let home = tempfile::tempdir().unwrap();
        let settings = Settings::for_test(home.path(), "http://hub.example.com");
        tokio::fs::create_dir_all(settings.hub().home).await.unwrap();
        tokio::fs::write(local_token_file(&settings.hub().home), "token").await.unwrap();
        let error = HubApi::on_this_computer(&settings).await.unwrap_err();
        assert!(error.to_string().contains("another computer"), "{error:#}");
    }
}
