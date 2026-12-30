use std::sync::{Arc, Mutex};

use axum::{Router, body::Bytes, extract::State, http::HeaderMap, response::Response};
use tokio::net::TcpListener;

#[derive(Clone, Debug)]
pub(crate) struct Received {
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
}

impl Received {
    pub(crate) fn header(&self, name: &str) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

/// Writes down every request and always gives the same reply.
pub(crate) struct Server {
    pub(crate) url: String,
    received: Arc<Mutex<Vec<Received>>>,
}

type Shared = (Arc<Mutex<Vec<Received>>>, u16, Option<(&'static str, String)>);

impl Server {
    pub(crate) async fn start(status: u16, header: Option<(&'static str, String)>) -> Self {
        let received = Arc::new(Mutex::default());
        let receive = async |State((all, status, header)): State<Shared>, headers: HeaderMap, body: Bytes| {
            all.lock().unwrap().push(Received { headers, body });
            let reply = Response::builder().status(status);
            let reply = match header {
                Some((name, value)) => reply.header(name, value),
                None => reply,
            };
            reply.body(axum::body::Body::empty()).unwrap()
        };
        let app = Router::new().fallback(receive).with_state((Arc::clone(&received), status, header));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { url, received }
    }

    pub(crate) fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}
