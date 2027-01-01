//! What a system that wants to connect does.

use axum::http::{
    HeaderMap, HeaderValue,
    header::{AUTHORIZATION, HOST},
};
use huxflux_access::{
    ConnectPage, NewConnectRequest, Tokens, Trade, Visit, allow_connect, ask_to_connect, authenticate_visit,
    connect_page, connect_requests, give_grant, renew_tokens, trade_grant,
};
use huxflux_kernel::{ConnectRequestId, ConnectionId, Result};
use huxflux_policy::Caller;

use super::{Hub, some_rights};

pub(crate) const CLIENT: &str = "https://agents.example/client.json";
pub(crate) const VERIFIER: &str = "a-secret-that-only-the-system-has-0123456789";

pub(crate) fn asking(state: Option<&str>) -> NewConnectRequest {
    NewConnectRequest {
        client: "https://agents.example/client.json".into(),
        address: Some("agents.example".into()),
        name: "Helper".into(),
        picture: None,
        redirect: "https://agents.example/back?from=hub".parse().unwrap(),
        state: state.map(Into::into),
        challenge: huxflux_access::hash_token(VERIFIER),
        audience: "https://hub.example/mcp".into(),
    }
}

impl Hub {
    pub(crate) async fn asked(&self) -> (ConnectRequestId, String) {
        self.write(|tx| ask_to_connect(tx, &asking(Some("a b&c")))).await.unwrap()
    }

    pub(crate) async fn page(&self, page: &str) -> ConnectPage {
        let (page, now_ms) = (page.to_owned(), self.store.clock.now().as_millisecond());
        self.store.read(move |connection| connect_page(connection, &page, now_ms)).await.unwrap()
    }

    pub(crate) async fn allowed(&self, id: ConnectRequestId, code: &str) -> Result<ConnectionId> {
        let code = code.to_owned();
        self.write(move |tx| allow_connect(tx, Caller::User, id, &code, ("Helper", None, some_rights())))
            .await
    }

    pub(crate) async fn code_on(&self, page: &str) -> String {
        match self.page(page).await {
            ConnectPage::Waiting { code, .. } => code,
            other => panic!("{other:?}"),
        }
    }

    pub(crate) async fn waiting(&self) -> usize {
        self.store.read(connect_requests).await.unwrap().len()
    }
}

impl Hub {
    /// The system has its grant.
    pub(crate) async fn granted(&self) -> String {
        let (id, page) = self.asked().await;
        let code = self.code_on(&page).await;
        self.allowed(id, &code).await.unwrap();
        let back = self.write(move |tx| give_grant(tx, &page)).await.unwrap().unwrap();
        back.query_pairs().find(|(name, _)| name == "code").unwrap().1.into_owned()
    }

    pub(crate) async fn trade(
        &self,
        grant: &str,
        change: impl FnOnce(&mut Trade<'_>) + Send + 'static,
    ) -> Option<Tokens> {
        let grant = grant.to_owned();
        let trade = move |tx: &mut huxflux_store::Tx<'_>| {
            let mut trade = Trade {
                grant: &grant,
                client: CLIENT,
                redirect: Some("https://agents.example/back?from=hub"),
                verifier: VERIFIER,
                audience: Some("https://hub.example/mcp"),
            };
            change(&mut trade);
            trade_grant(tx, trade)
        };
        self.write(trade).await.unwrap()
    }

    pub(crate) async fn signed_in(&self) -> Tokens {
        let grant = self.granted().await;
        self.trade(&grant, |_| {}).await.unwrap()
    }

    pub(crate) async fn renew(&self, tokens: &Tokens) -> Option<Tokens> {
        let refresh = tokens.refresh.clone();
        self.write(move |tx| renew_tokens(tx, &refresh, CLIENT, None)).await.unwrap()
    }

    /// At an address of this hub, or of something that says it is.
    pub(crate) async fn comes(&self, token: &str, host: &'static str, path: &str) -> Result<ConnectionId> {
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static(host));
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        headers.insert(AUTHORIZATION, HeaderValue::from_str(&format!("Bearer {token}")).unwrap());
        let (visit, now_ms) = (Visit::new(&headers, path)?, self.store.clock.now().as_millisecond());
        self.store.read(move |connection| Ok(authenticate_visit(connection, &visit, now_ms)?.id)).await
    }

    pub(crate) async fn is_in(&self, tokens: &Tokens) -> bool {
        self.comes(&tokens.access, "hub.example", "/mcp").await.is_ok()
    }
}
