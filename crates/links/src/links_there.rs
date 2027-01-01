//! Requests to another system, with the address guard and with the sign-in of its link.

use huxflux_access::Person;
use huxflux_commonartifacts::{api_address, elsewhere};
use huxflux_outbound::{LONGEST, Network, Outcome, Trouble, answer, limited, read};
use reqwest::{Method, RequestBuilder};
use serde_json::Value;
use url::Url;

use crate::{
    links_a2a::{Reply, Sent, Task},
    links_extension::{EXTENSION, EXTENSION_HEADER},
    links_protocol::{Description, Found, Listing, News, VERSION, WELL_KNOWN},
};

const MOST_PICTURE: usize = 1024 * 1024;

/// A system with a token that works.
#[derive(Clone)]
pub(crate) struct There {
    pub(crate) network: Network,
    /// As the user entered it.
    pub(crate) url: Url,
    pub(crate) api: Url,
    pub(crate) token: String,
}

pub(crate) async fn describe(network: &Network, url: &Url) -> Outcome<(Description, Url)> {
    let nothing = Trouble::Broken("it can't be linked with this hub.");
    let address = url.join(WELL_KNOWN).map_err(|_| Trouble::Broken("its address is wrong."))?;
    let about = async { read(answer(network.to(url).get(address).timeout(LONGEST)).await?).await };
    let about: Description = match about.await {
        Err(Trouble::Broken(_) | Trouble::Refused(_)) => return Err(nothing),
        other => other?,
    };
    if !about.versions.contains(&VERSION) {
        return Err(Trouble::Broken("it needs a newer version of this hub."));
    }
    let api = api_address(url, &about.api)?;
    Ok((about, api))
}

/// Loaded without the sign-in, because it can be anywhere. `None` if it isn't a picture that is safe to show.
pub(crate) async fn picture(network: &Network, url: &Url, address: &str) -> Option<Vec<u8>> {
    let address = elsewhere(url, address).ok()?;
    let response = answer(network.to(&address).get(address).timeout(LONGEST)).await.ok()?;
    if response.content_length().is_some_and(|size| size > MOST_PICTURE as u64) {
        return None;
    }
    let content = limited(response).await.ok()?;
    (content.len() <= MOST_PICTURE && huxflux_files::is_image(&content)).then_some(content)
}

impl There {
    fn ask(&self, method: Method, address: Url) -> RequestBuilder {
        self.network.to(&address).request(method, address).bearer_auth(&self.token).timeout(LONGEST)
    }

    fn at(&self, name: &str) -> Outcome<Url> {
        self.api.join(name).map_err(|_| Trouble::Broken("its address is wrong."))
    }

    pub(crate) async fn me(&self) -> Outcome<Person> {
        let me: Person = read(answer(self.ask(Method::GET, self.at("me")?)).await?).await?;
        me.checked().map_err(|_| Trouble::Broken("it doesn't say who you are there."))
    }

    pub(crate) async fn bots(&self) -> Outcome<Vec<Found>> {
        let all: Listing = read(answer(self.ask(Method::GET, self.at("agents")?)).await?).await?;
        Ok(all.usable(&self.url))
    }

    pub(crate) async fn tell(&self, news: &News) -> Outcome<()> {
        answer(self.ask(Method::PUT, self.at("link")?).json(news)).await.map(drop)
    }

    pub(crate) async fn end(&self) -> Outcome<()> {
        answer(self.ask(Method::DELETE, self.at("link")?)).await.map(drop)
    }

    /// `path` is added to the address of a bot. Its last part can come from the other system.
    fn to_bot(&self, method: Method, bot: &str, path: &[&str]) -> Outcome<RequestBuilder> {
        let wrong = || Trouble::Broken("its address is wrong.");
        // It was checked when it was saved, and the sign-in may go nowhere else.
        let mut address = api_address(&self.url, bot)?;
        address.path_segments_mut().map_err(|()| wrong())?.pop_if_empty().extend(path);
        let request = self.ask(method, address);
        Ok(request.header("A2A-Version", "1.0").header(EXTENSION_HEADER, EXTENSION))
    }

    pub(crate) async fn send(&self, bot: &str, message: &Value) -> Outcome<Reply> {
        let request = self.to_bot(Method::POST, bot, &["message:send"])?.json(message);
        let sent: Sent = read(answer(request).await?).await?;
        sent.reply().ok_or(Trouble::Broken("its answer has another form."))
    }

    pub(crate) async fn look(&self, bot: &str, task: &str) -> Outcome<Reply> {
        if matches!(task, "." | "..") {
            return Err(Trouble::Broken("it has an ID that can't be asked for."));
        }
        let request = self.to_bot(Method::GET, bot, &["tasks", task])?;
        let task: Task = read(answer(request).await?).await?;
        task.reply().ok_or(Trouble::Broken("its answer has another form."))
    }
}
