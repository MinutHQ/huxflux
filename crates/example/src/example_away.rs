//! A relay on this computer, and the part of an app that reaches the hub through it.

use std::future::pending;

use anyhow::Context;
use huxflux_relay::{Limits, Relay, serve};
use huxflux_testkit::{Phone, identity};
use huxflux_tunnel::Link;
use serde_json::json;
use tokio::net::TcpListener;

use crate::example_hub::Example;

/// What goes to its address is encrypted and comes to the hub through the relay. The link is for another app.
pub(crate) async fn phone(example: &Example) -> anyhow::Result<(Phone, String)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let relay = format!("http://{}", listener.local_addr()?);
    tokio::spawn(serve(listener, Relay::new(Limits::default()), pending()));
    example.client.post("/v1/remote", &json!({ "relay": relay })).await;
    let made = example.client.post("/v1/remote/links", &json!({})).await;
    let link = made.get("link").and_then(|link| link.as_str()).context("no link")?;
    let known = link.parse::<Link>().map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok((Phone::new(&known, identity()).await, link.to_owned()))
}
