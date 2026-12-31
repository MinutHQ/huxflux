use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use huxflux_relay::{Door, Limits, Relay, routes, serve_strangers};
use reqwest::Certificate;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split},
    net::{TcpListener, TcpStream},
};

use crate::{CertificateIssuer, Client};

/// A relay that gives hubs web addresses, and an issuer of certificates that finds them.
pub struct WebAddresses {
    /// For hubs.
    pub relay: String,
    /// Where all names lead.
    pub address: SocketAddr,
    pub issuer: CertificateIssuer,
    heard: Arc<Mutex<Vec<u8>>>,
}

impl WebAddresses {
    pub async fn start() -> Self {
        let bind = async || TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (web, door, entrance) = (bind().await, bind().await, bind().await);
        let address = entrance.local_addr().unwrap();
        let names = Some(format!("hubs.test:{}", address.port()).parse().unwrap());
        let relay = Relay::new(Limits { names, ..Limits::default() });
        let url = format!("http://{}/", web.local_addr().unwrap());
        let (app, behind) = (routes(relay.clone()), door.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(web, app).await });
        tokio::spawn(serve_strangers(door, relay, Door::default()));
        let heard = Arc::<Mutex<Vec<u8>>>::default();
        let listening = Arc::clone(&heard);
        tokio::spawn(async move {
            while let Ok((near, _)) = entrance.accept().await {
                let far = TcpStream::connect(behind).await.unwrap();
                near.set_nodelay(true).unwrap();
                far.set_nodelay(true).unwrap();
                let ((from_near, to_near), (from_far, to_far)) = (split(near), split(far));
                tokio::spawn(listen(from_near, to_far, Arc::clone(&listening)));
                tokio::spawn(listen(from_far, to_near, Arc::clone(&listening)));
            }
        });
        let issuer = CertificateIssuer::start().await;
        issuer.names_lead_to(address);
        Self { relay: url, address, issuer, heard }
    }

    /// Everything that came to the relay for hubs and went back, as the relay sees it.
    pub fn heard(&self) -> Vec<u8> {
        self.heard.lock().unwrap().clone()
    }

    /// An ordinary client, which trusts the issuer. `address` is what the hub says about itself.
    pub fn client(&self, address: &str, key: Option<&str>) -> Client {
        let trusted = Certificate::from_pem(self.issuer.certificate.as_bytes()).unwrap();
        let name = address.trim_start_matches("https://").split(':').next().unwrap();
        let http = reqwest::Client::builder().no_proxy().tls_certs_only([trusted]);
        let http = http.resolve(name, self.address).build().unwrap();
        Client::with(http, address, key.map(ToOwned::to_owned))
    }
}

async fn listen(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    heard: Arc<Mutex<Vec<u8>>>,
) {
    let mut part = vec![0; 16 * 1024];
    while let Ok(size @ 1..) = from.read(&mut part).await {
        heard.lock().unwrap().extend_from_slice(part.get(..size).unwrap());
        if to.write_all(part.get(..size).unwrap()).await.is_err() {
            break;
        }
    }
    to.shutdown().await.ok();
}
