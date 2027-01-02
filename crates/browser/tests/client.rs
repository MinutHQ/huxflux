use std::convert::Infallible;

use axum::{Router, body::Body, extract::Request, routing::any};
use bytes::{Bytes, BytesMut};
use huxflux_browser::{Client, Wire};
use huxflux_kernel::Result;
use huxflux_tunnel::{Identity, PublicKey, accept};
use hyper::{HeaderMap, Method, header::CONTENT_LENGTH, server::conn::http1};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, duplex},
    sync::mpsc::channel,
    task::{LocalSet, spawn_local},
};

fn identity() -> Identity {
    Identity::new(&Identity::generate().unwrap()).unwrap()
}

/// A page and a hub with a relay between them. Also returns what the page would use for its WebSocket.
async fn open(hub: Identity, expected: PublicKey) -> Result<(Client, Wire)> {
    let (near, far) = duplex(1024);
    let (mut from_hub, mut to_hub) = tokio::io::split(near);
    let (sender, mut sent) = channel::<Bytes>(1000);
    let wire = Wire::new(move |bytes| sender.try_send(Bytes::copy_from_slice(bytes)).unwrap());
    spawn_local(async move {
        while let Some(bytes) = sent.recv().await {
            to_hub.write_all(&bytes).await.unwrap_or_default();
        }
    });
    let socket = wire.clone();
    spawn_local(async move {
        let mut buffer = BytesMut::new();
        while let Ok(1..) = from_hub.read_buf(&mut buffer).await {
            socket.receive(buffer.split().freeze());
        }
        socket.end();
    });
    spawn_local(async move {
        let Ok((io, _)) = accept(far, &hub).await else { return };
        let echo = any(async |request: Request| request.into_body());
        let endless = async || Body::from_stream(futures_util::stream::repeat(Ok::<_, Infallible>("more")));
        let routes = Router::new().route("/echo", echo).route("/endless", any(endless));
        let serving =
            http1::Builder::new().serve_connection(TokioIo::new(io), TowerToHyperService::new(routes));
        serving.await.unwrap_or_default();
    });
    let (client, work) = Client::open(wire.clone(), &identity(), expected).await?;
    spawn_local(work);
    Ok((client, wire))
}

#[tokio::test]
async fn one_connection_carries_large_requests_one_after_the_other() {
    let test = async {
        let hub = identity();
        let (mut client, _) = open(hub.clone(), hub.public()).await.unwrap();
        for size in [0, 10, 300_000] {
            let content: Vec<u8> = (0..size).map(|index: usize| index.to_le_bytes()[0]).collect();
            let headers = HeaderMap::from_iter([(CONTENT_LENGTH, size.into())]);
            let (sender, answer) = client.request(Method::PUT, "/echo".parse().unwrap(), headers);
            let parts = content.clone();
            let sending = async move {
                for part in parts.chunks(70_000) {
                    sender.send(Bytes::copy_from_slice(part)).await.unwrap();
                }
            };
            let receiving = async {
                let (mut answer, mut found) = (answer.await.unwrap(), Vec::new());
                assert_eq!(answer.status, 200);
                while let Some(part) = answer.next().await.unwrap() {
                    found.extend(part);
                }
                found
            };
            let ((), found) = tokio::join!(sending, receiving);
            assert!(found == content && client.is_usable().await, "{size}");
        }
    };
    LocalSet::new().run_until(test).await;
}

#[tokio::test]
async fn another_hub_is_refused() {
    let test = async {
        let error = open(identity(), identity().public()).await.err().unwrap();
        assert_eq!(error.code(), "not_secure");
    };
    LocalSet::new().run_until(test).await;
}

#[tokio::test]
async fn an_answer_that_was_cut_off_is_never_taken_for_a_whole_one() {
    let test = async {
        let hub = identity();
        let (mut client, wire) = open(hub.clone(), hub.public()).await.unwrap();
        let (_, answer) = client.request(Method::GET, "/endless".parse().unwrap(), HeaderMap::new());
        let mut answer = answer.await.unwrap();
        assert!(answer.next().await.unwrap().is_some());
        wire.end();
        let error = loop {
            match answer.next().await {
                Ok(part) => assert!(part.is_some()),
                Err(error) => break error,
            }
        };
        assert_eq!(error.code(), "connection_lost");
        assert!(!client.is_usable().await);
    };
    LocalSet::new().run_until(test).await;
}
