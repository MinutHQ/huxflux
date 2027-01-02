//! Requests to the hub, at home or through the relay. Everything above doesn't know which it is.

use std::{io, sync::PoisonError};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use huxflux_kernel::{ErrorKind, Token};
use huxflux_tunnel::{App, Identity, Session};
use huxflux_viewer::Hub as Distant;
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    header::{AUTHORIZATION, HeaderName, HeaderValue},
};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    sync::{Mutex, watch},
    time::timeout,
};
use url::Url;

use crate::{
    sdk_http::{Content, TOO_SLOW, collect, too_slow},
    sdk_keys::AtRelay,
    sdk_problem::{Failure, Problem, Result},
    sdk_state::{Greeting, HubState},
    sdk_timing::Timing,
};

/// Says which API this was made for, so that a later hub can tell an app that is too old.
const API: (HeaderName, HeaderValue) =
    (HeaderName::from_static("huxflux-api"), HeaderValue::from_static("1"));

pub(crate) struct Ask {
    pub(crate) method: Method,
    pub(crate) path: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
}

/// Where the hub is.
#[derive(Clone)]
struct Home {
    http: Client,
    url: Url,
    authorization: HeaderValue,
}

pub(crate) struct Ways {
    home: Option<Home>,
    distant: Mutex<Option<(AtRelay, Distant)>>,
    token: Token,
    identity: Identity,
    state: watch::Sender<HubState>,
    /// The one in use. Wakes requests that go over one that is given up.
    used: watch::Sender<Option<Way>>,
    /// The one that may be broken.
    suspect: watch::Sender<Option<Way>>,
    /// Afterwards, nothing opens it again. The work that is stopped can still be on its last step.
    has_ended: std::sync::Mutex<bool>,
    timing: Timing,
}

/// `number` is new each time, so that the same way made again isn't the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Way {
    pub(crate) through_relay: bool,
    number: u32,
}

#[derive(Deserialize)]
struct Refused {
    error: Problem,
}

impl Ask {
    pub(crate) fn get(path: impl Into<String>) -> Self {
        Self { method: Method::GET, path: path.into(), headers: HeaderMap::new(), body: Bytes::new() }
    }

    pub(crate) fn json(method: Method, path: impl Into<String>, data: &Value) -> Self {
        let body = if data.is_null() { Bytes::new() } else { data.to_string().into() };
        Self { method, path: path.into(), headers: HeaderMap::new(), body }
    }

    pub(crate) fn with(mut self, name: HeaderName, value: &str) -> Result<Self> {
        let value = HeaderValue::from_str(value)
            .map_err(|_| Problem::new("invalid_request", "A header is wrong."))?;
        self.headers.insert(name, value);
        Ok(self)
    }
}

impl Ways {
    pub(crate) fn new(
        home: Option<(Client, Url)>,
        token: Token,
        identity: Identity,
        state: watch::Sender<HubState>,
        timing: Timing,
    ) -> Result<Self> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", token.reveal()))
            .map_err(|_| Problem::new("invalid_token", "This is not a token of a hub."))?;
        authorization.set_sensitive(true);
        Ok(Self {
            home: home.map(|(http, url)| Home { http, url, authorization }),
            distant: Mutex::default(),
            token,
            identity,
            state,
            used: watch::Sender::new(None),
            suspect: watch::Sender::new(None),
            has_ended: std::sync::Mutex::default(),
            timing,
        })
    }

    pub(crate) fn identity(&self) -> &Identity {
        &self.identity
    }

    /// `session` is for a relay that asks who the user is.
    pub(crate) async fn set_relay(
        &self,
        http: Client,
        relay: AtRelay,
        session: Option<Session>,
    ) -> Result<()> {
        let app = App {
            http,
            relay: relay.url.clone(),
            hub: relay.hub.clone(),
            key: relay.key,
            identity: self.identity.clone(),
            session,
            pass: None,
        };
        let distant = Distant::new(app, &self.token)?;
        *self.distant.lock().await = Some((relay, distant));
        Ok(())
    }

    pub(crate) async fn relay(&self) -> Option<AtRelay> {
        self.distant.lock().await.as_ref().map(|(relay, _)| relay.clone())
    }

    /// For a preview, which needs a connection of its own kind.
    pub(crate) async fn distant(&self) -> Option<Distant> {
        self.distant.lock().await.as_ref().map(|(_, distant)| distant.clone())
    }

    /// Finds a way that works now: home first, because it is faster. Requests can use it once it is `open`.
    pub(crate) async fn find(&self) -> Result<(Way, Greeting), Failure> {
        self.used.send_replace(None);
        let number = fastrand::u32(..);
        let mut failed = Failure::NoAnswer(Problem::unavailable("It has no address."));
        if self.home.is_some() {
            let way = Way { through_relay: false, number };
            match timeout(self.timing.home, self.greet(way)).await {
                Ok(Ok(greeting)) => return Ok((way, greeting)),
                Ok(Err(failure)) => failed = failure,
                Err(_) => failed = Failure::NoAnswer(Problem::unavailable("It took too long.")),
            }
        }
        let Some(distant) = self.distant().await else { return Err(failed) };
        distant.connect_again().await;
        let way = Way { through_relay: true, number };
        Ok((way, self.greet(way).await?))
    }

    async fn greet(&self, way: Way) -> Result<Greeting, Failure> {
        let sent = timeout(self.timing.answer, self.send_over(way, Ask::get("/v1/remote")));
        let response = sent.await.map_err(|_| too_slow())??;
        let text = self.read(response).await?;
        serde_json::from_slice(&text)
            .map_err(|_| Failure::NoAnswer(Problem::unavailable("Something else answers there.")))
    }

    pub(crate) fn open(&self, way: Way) {
        self.turn(Some(way), HubState::Connected { through_relay: way.through_relay }, false);
    }

    /// Ends all requests on their way, which may never get an answer.
    pub(crate) fn close(&self, state: HubState) {
        self.turn(None, state, false);
    }

    /// The same for good.
    pub(crate) fn end(&self, state: HubState) {
        self.turn(None, state, true);
    }

    fn turn(&self, way: Option<Way>, state: HubState, is_end: bool) {
        let mut has_ended = self.has_ended.lock().unwrap_or_else(PoisonError::into_inner);
        if !*has_ended {
            *has_ended = is_end;
            self.used.send_replace(way);
            self.state.send_replace(state);
        }
    }

    /// Waits as long as it takes.
    pub(crate) async fn opened(&self) -> Option<Way> {
        self.used.subscribe().wait_for(Option::is_some).await.ok().and_then(|way| *way)
    }

    /// Waits only if nobody knows yet whether there is a way.
    pub(crate) async fn way_now(&self) -> Result<Way, Failure> {
        let mut state = self.state.subscribe();
        loop {
            if let Some(way) = *self.used.borrow() {
                return Ok(way);
            }
            if let Some(problem) = state.borrow_and_update().problem() {
                return Err(Failure::NoAnswer(problem));
            }
            if state.changed().await.is_err() {
                return Err(Failure::NoAnswer(Problem::unavailable("")));
            }
        }
    }

    /// The whole answer, if it isn't a refusal.
    pub(crate) async fn ask(&self, ask: Ask) -> Result<Bytes, Failure> {
        let way = self.way_now().await?;
        self.ask_over(way, ask).await
    }

    pub(crate) async fn ask_over(&self, way: Way, ask: Ask) -> Result<Bytes, Failure> {
        self.while_open(way, async { self.read(self.send_over(way, ask).await?).await }).await
    }

    /// An answer that is read bit by bit.
    pub(crate) async fn start(&self, ask: Ask) -> Result<Response<Content>, Failure> {
        self.start_over(self.way_now().await?, ask).await
    }

    pub(crate) async fn start_over(&self, way: Way, ask: Ask) -> Result<Response<Content>, Failure> {
        self.while_open(way, async { self.check(self.send_over(way, ask).await?).await }).await
    }

    /// Waits until another way is in use, or none.
    pub(crate) async fn left(&self, way: Way) {
        drop(self.used.subscribe().wait_for(|used| *used != Some(way)).await);
    }

    /// With the token, for a connection that is no request.
    pub(crate) fn at_home(&self) -> Option<(Client, &str, &Token)> {
        let Home { http, url, .. } = self.home.as_ref()?;
        Some((http.clone(), url.as_str().trim_end_matches('/'), &self.token))
    }

    async fn while_open<T>(
        &self,
        way: Way,
        work: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let result = tokio::select! {
            result = work => result,
            () = self.left(way) => Err(Failure::NoAnswer(Problem::unavailable("The connection was lost."))),
        };
        let is_suspect = match &result {
            Ok(_) => false,
            // Events then tell whether the hub is still there.
            Err(Failure::NoAnswer(problem)) => problem.code != TOO_SLOW,
            Err(Failure::Refused(status, problem)) => {
                *status == StatusCode::UNAUTHORIZED || ["not_paired", "app_too_old"].contains(&&*problem.code)
            }
        };
        if is_suspect {
            self.suspect.send_replace(Some(way));
        }
        result
    }

    /// Returns when a request has found out that the way in use is broken.
    pub(crate) async fn broken(&self) {
        let way = *self.used.borrow();
        drop(self.suspect.subscribe().wait_for(|suspect| way.is_none() || *suspect == way).await);
    }

    async fn send_over(&self, way: Way, ask: Ask) -> Result<Response<Content>, Failure> {
        // In a box, because it is large, and everything above has it in itself.
        let patient = Box::pin(async {
            if way.through_relay {
                let distant = self.distant().await;
                let distant =
                    distant.ok_or_else(|| Failure::NoAnswer(Problem::unavailable("It has no relay.")))?;
                send_far(&distant, ask).await
            } else {
                let home = self.home.as_ref();
                send_home(
                    home.ok_or_else(|| Failure::NoAnswer(Problem::unavailable("It has no address.")))?,
                    ask,
                )
                .await
            }
        });
        timeout(self.timing.long_answer, patient).await.map_err(|_| too_slow())?
    }

    async fn check(&self, response: Response<Content>) -> Result<Response<Content>, Failure> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let text = collect(response.into_body(), self.timing.silence).await?;
        let problem = match serde_json::from_slice(&text) {
            _ if status == StatusCode::UPGRADE_REQUIRED => {
                Problem::new("app_too_old", "This app is too old for the hub. Update it.")
            }
            Ok(Refused { error }) => error,
            Err(_) => Problem::new("unclear_answer", format!("The hub answered {status}.")),
        };
        Err(Failure::Refused(status, problem))
    }

    async fn read(&self, response: Response<Content>) -> Result<Bytes, Failure> {
        collect(self.check(response).await?.into_body(), self.timing.silence).await
    }
}

async fn send_home(home: &Home, ask: Ask) -> Result<Response<Content>, Failure> {
    let url = format!("{}{}", home.url.as_str().trim_end_matches('/'), ask.path);
    let request = home.http.request(ask.method, url).headers(ask.headers);
    let request = request.header(API.0, API.1).header(AUTHORIZATION, home.authorization.clone());
    let json = HeaderValue::from_static("application/json");
    let mut request = request.body(ask.body).build().map_err(lost)?;
    request.headers_mut().entry(hyper::header::CONTENT_TYPE).or_insert(json);
    let response = home.http.execute(request).await.map_err(lost)?;
    Ok(Response::from(response).map(|body: reqwest::Body| body.map_err(io::Error::other).boxed_unsync()))
}

/// Without the address, also in the log. What the user typed can be in it, such as an address with a password.
fn lost(error: reqwest::Error) -> Failure {
    let error = error.without_url();
    tracing::debug!("the hub didn't answer: {error:?}");
    Failure::NoAnswer(Problem::unavailable(if error.is_connect() { "Nothing answers there." } else { "" }))
}

async fn send_far(distant: &Distant, ask: Ask) -> Result<Response<Content>, Failure> {
    let body = Full::new(ask.body).map_err(|never| match never {}).boxed_unsync();
    let mut request = Request::new(body);
    *request.method_mut() = ask.method;
    *request.uri_mut() = ask.path.parse().map_err(|_| {
        Failure::Refused(StatusCode::BAD_REQUEST, Problem::new("invalid_request", "This is not a path."))
    })?;
    *request.headers_mut() = ask.headers;
    request.headers_mut().insert(API.0, API.1);
    let response = distant.carry(request).await.map_err(|error| match error.kind() {
        ErrorKind::Internal => Failure::NoAnswer(Problem::unavailable("")),
        _ => Failure::NoAnswer(error.into()),
    })?;
    Ok(response.map(|body| body.map_err(io::Error::other).boxed_unsync()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_its_end_nothing_opens_it_again() {
        let identity = Identity::new(&Identity::generate().unwrap()).unwrap();
        let state = watch::Sender::new(HubState::NotPaired);
        let ways = Ways::new(None, String::from("token").into(), identity, state.clone(), Timing::default())
            .unwrap();
        let way = Way { through_relay: false, number: 1 };
        ways.open(way);
        assert_eq!(*ways.used.borrow(), Some(way));
        ways.end(HubState::AppTooOld);
        ways.open(way);
        ways.close(HubState::NotPaired);
        assert_eq!((*ways.used.borrow(), &*state.borrow()), (None, &HubState::AppTooOld));
    }
}
