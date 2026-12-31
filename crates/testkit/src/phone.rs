use std::sync::Arc;

use huxflux_tunnel::{App, Identity, Link};
use serde_json::{Value, json};
use tokio::{io::copy_bidirectional, net::TcpListener, task::JoinSet};

use crate::Client;

/// A new one each time.
pub fn identity() -> Identity {
    Identity::new(&Identity::generate().unwrap()).unwrap()
}

/// Makes the hub look as if it was on the app's own computer. A client can then be used as at home.
pub struct Phone {
    pub app: Arc<App>,
    pub url: String,
    pub token: Option<String>,
    _forwarding: JoinSet<()>,
}

impl Phone {
    pub async fn new(link: &Link, identity: Identity) -> Self {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (relay, hub, key) = (link.relay.clone(), link.hub.clone(), link.key);
        let app = Arc::new(App { http, relay, hub, key, identity, session: None, pass: None });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mut forwarding = JoinSet::new();
        let used = Arc::clone(&app);
        forwarding.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((mut near, _)) = listener.accept().await {
                let app = Arc::clone(&used);
                connections.spawn(async move {
                    if let Ok(mut far) = app.connect().await {
                        copy_bidirectional(&mut near, &mut far).await.ok();
                    }
                });
            }
        });
        Self { app, url, token: None, _forwarding: forwarding }
    }

    /// With connections of its own, as after a restart of the app.
    pub fn client(&self) -> Client {
        Client::new(&self.url, self.token.clone())
    }

    pub async fn pair(&mut self, link: &Link) -> String {
        let content = json!({ "code": link.code, "name": "phone" });
        let paired = self.client().post("/v1/clients/pair", &content).await;
        let text = |field: &str| paired.get(field).and_then(Value::as_str).unwrap().to_owned();
        self.token = Some(text("token"));
        text("id")
    }
}
