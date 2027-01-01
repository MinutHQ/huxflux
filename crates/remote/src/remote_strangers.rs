//! One connection of a stranger to the hub's web address. Only what is for agents outside answers here.

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    extract::{Request, State},
    http::{
        HeaderValue,
        header::{CONNECTION, HOST, WWW_AUTHENTICATE},
    },
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
};
use huxflux_access::{Visit, authenticate_visit, challenge};
use huxflux_kernel::{Error, ErrorKind, Result};
use huxflux_tunnel::Bytes;
use huxflux_web::{Failed, Web};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use rustls::server::Acceptor;
use tokio::{io::AsyncWriteExt, select, sync::Notify, time::timeout};
use tokio_rustls::{LazyConfigAcceptor, server::TlsStream};

use crate::{
    remote_connection::{http, until_proved},
    remote_outside_model::{Doorway, WebAddress, Welcome},
    remote_outside_service::changed,
    remote_outside_store::is_on,
};

/// Of the encryption.
const TO_START: Duration = Duration::from_secs(10);

pub(crate) async fn serve_outside(
    io: impl Bytes + 'static,
    web: Web,
    doorway: &Doorway,
    api: Router,
) -> Result<()> {
    // Before the look, so that a change in between is noticed.
    let mut events = web.store.subscribe();
    if !web.store.read(is_on).await? {
        return Ok(());
    }
    let start = timeout(TO_START, start(io, doorway, web.store.clock.now().as_millisecond())).await;
    let Some((io, address)) = start.map_err(|_| refused("It took too long."))?? else { return Ok(()) };
    let proved = Arc::new(Notify::new());
    let store = web.store.clone();
    let routes = TowerToHyperService::new(routes(web, api, address, Arc::clone(&proved)));
    // Without upgrades, because nothing here needs them.
    let serving = http().serve_connection(TokioIo::new(io), routes);
    let closed = async {
        loop {
            changed(&mut events).await;
            if !store.read(is_on).await.unwrap_or(false) {
                return;
            }
        }
    };
    select! {
        result = serving => result.unwrap_or_else(|error| tracing::debug!("a stranger's connection ended: {error}")),
        () = closed => {}
        () = until_proved(&proved) => {}
    }
    Ok(())
}

fn refused(reason: &str) -> Error {
    Error::denied("not_welcome", format!("A stranger did not get in. {reason}"))
}

/// The encrypted connection, or `None` if it was the issuer, which only wanted to see the certificate.
async fn start<B: Bytes>(
    io: B,
    doorway: &Doorway,
    now_ms: i64,
) -> Result<Option<(TlsStream<B>, WebAddress)>> {
    let failed = |error: std::io::Error| refused(&error.to_string());
    let start = LazyConfigAcceptor::new(Acceptor::default(), io).await.map_err(failed)?;
    let hello = start.client_hello();
    let welcome = doorway.welcome(hello.server_name(), hello.alpn().into_iter().flatten(), now_ms);
    match welcome.ok_or_else(|| refused("Nothing is served by that name."))? {
        Welcome::Challenge(config) => {
            start.into_stream(config).await.map_err(failed)?.shutdown().await.ok();
            Ok(None)
        }
        Welcome::Stranger(config, address) => {
            Ok(Some((start.into_stream(config).await.map_err(failed)?, address)))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    ToAnybody,
    WithKey,
    Nothing,
}

/// The path is compared as it came, which the hub's router does too.
fn answer(path: &str) -> Answer {
    match path {
        "/.well-known/agent-card.json"
        | "/.well-known/oauth-authorization-server"
        | "/.well-known/oauth-protected-resource"
        | "/.well-known/oauth-protected-resource/mcp"
        | "/.well-known/oauth-protected-resource/a2a"
        | "/oauth/authorize"
        | "/oauth/token"
        | "/oauth/revoke"
        | "/oauth/register" => Answer::ToAnybody,
        _ if path.strip_prefix("/oauth/wait/").is_some_and(|page| !page.contains('/')) => Answer::ToAnybody,
        "/mcp" => Answer::WithKey,
        _ if path.starts_with("/a2a/") => Answer::WithKey,
        _ => Answer::Nothing,
    }
}

/// `proved` hears once somebody has shown the key of a connection.
fn routes(web: Web, api: Router, address: WebAddress, proved: Arc<Notify>) -> Router {
    Router::new()
        .fallback_service(api)
        .layer(from_fn_with_state((web, proved), check))
        .layer(from_fn(move |request, next| say_address(address.clone(), request, next)))
}

/// Before the content is read. What is open to anybody takes little, and keeps only a few requests for minutes.
async fn check(State((web, proved)): State<(Web, Arc<Notify>)>, request: Request, next: Next) -> Response {
    match answer(request.uri().path()) {
        Answer::ToAnybody => return next.run(request).await,
        Answer::WithKey => {}
        Answer::Nothing => {
            let error = Error::not_found("no_such_endpoint", "This hub has nothing at this address.");
            return Failed(error).into_response();
        }
    }
    let (headers, path) = (request.headers(), request.uri().path());
    let how = challenge(headers, path);
    let known = match Visit::new(headers, path) {
        Ok(visit) => {
            let now_ms = web.store.clock.now().as_millisecond();
            web.store.read(move |connection| authenticate_visit(connection, &visit, now_ms)).await.map(drop)
        }
        Err(error) => Err(error),
    };
    let Err(error) = known else {
        proved.notify_one();
        return next.run(request).await;
    };
    let is_unknown = error.kind() == ErrorKind::Unauthenticated;
    let mut refusal = Failed(error).into_response();
    if is_unknown {
        let headers = refusal.headers_mut();
        headers.insert(WWW_AUTHENTICATE, how);
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
    refusal
}

/// The card names the address where it was read, and a stranger could write any other.
async fn say_address(address: WebAddress, mut request: Request, next: Next) -> Response {
    let headers = request.headers_mut();
    if let Ok(host) = HeaderValue::from_str(&address.authority) {
        headers.insert(HOST, host);
    }
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use huxflux_policy::Caller;
    use huxflux_store::Store;
    use rcgen::{CertificateParams, KeyPair};
    use rustls::{
        ClientConfig, RootCertStore,
        crypto::aws_lc_rs::default_provider,
        pki_types::{CertificateDer, pem::PemObject},
    };
    use tokio::io::{AsyncReadExt, duplex};
    use tokio_rustls::TlsConnector;

    use super::*;
    use crate::{
        commands::{set_outside::set_outside, use_relay::use_relay},
        remote_issuer::{read_certificate, serve_with},
        remote_outside_model::Issued,
    };

    const NAME: &str = "one.example";

    /// The relay ends them too, but the hub doesn't rely on that.
    #[tokio::test]
    async fn turning_it_off_ends_an_open_connection_whatever_the_relay_does() {
        let folder = tempfile::TempDir::new().unwrap();
        let (store, service) = Store::open(&folder.path().join("hub.db"), crate::MIGRATIONS).unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        tokio::spawn(huxflux_kernel::Service::run(Box::new(service), stop));
        let turn = |on| {
            store.write(move |tx| {
                use_relay(tx, Caller::User, Some("https://relay.example"))?;
                set_outside(tx, Caller::User, on, None)
            })
        };
        turn(true).await.unwrap();
        let key = KeyPair::generate().unwrap();
        let chain = CertificateParams::new([NAME.to_owned()]).unwrap().self_signed(&key).unwrap().pem();
        let about = read_certificate(&chain, NAME).unwrap();
        let issued = Issued { about: about.clone(), chain, key: key.serialize_pem() };
        let doorway = Doorway::default();
        doorway.set_address(WebAddress::read(&format!("https://{NAME}")));
        doorway.set_certificate(Some((about, serve_with(&issued).unwrap())));

        let (near, far) = duplex(64 * 1024);
        let api = Router::new().fallback(async || "here");
        let web = Web::new(store.clone());
        let serving = tokio::spawn(async move { serve_outside(far, web, &doorway, api).await });
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from_pem_slice(issued.chain.as_bytes()).unwrap()).unwrap();
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()));
        let config = config.with_safe_default_protocol_versions().unwrap();
        let config = Arc::new(config.with_root_certificates(roots).with_no_client_auth());
        let mut io = TlsConnector::from(config).connect(NAME.try_into().unwrap(), near).await.unwrap();
        io.write_all(b"GET /.well-known/agent-card.json HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        let mut answer = vec![0; 1000];
        let size = io.read(&mut answer).await.unwrap();
        assert!(answer.get(..size).unwrap().starts_with(b"HTTP/1.1 200"));
        turn(false).await.unwrap();
        timeout(Duration::from_secs(10), serving).await.unwrap().unwrap().unwrap();
    }

    #[test]
    fn only_what_is_for_outside_agents_is_reached() {
        for path in [
            "/.well-known/agent-card.json",
            "/.well-known/oauth-authorization-server",
            "/.well-known/oauth-protected-resource/mcp",
            "/oauth/authorize",
            "/oauth/token",
            "/oauth/wait/x",
        ] {
            assert_eq!(answer(path), Answer::ToAnybody, "{path}");
        }
        for path in ["/mcp", "/a2a/message:send", "/a2a/tasks/one:subscribe"] {
            assert_eq!(answer(path), Answer::WithKey, "{path}");
        }
        for path in [
            "",
            "/",
            "/a2a",
            "/mcp/",
            "/mcpx",
            "/v1/tasks",
            "/v1/mcp",
            "//mcp",
            "/tools/mcp",
            "/%6dcp",
            "/oauth",
            "/v1/connect-requests",
            "/oauth/../v1/agents",
        ] {
            assert_eq!(answer(path), Answer::Nothing, "{path}");
        }
    }
}
