use axum::Extension;
use huxflux_crashes::{routes, save_crash};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::CrashedPart::Hub;
use huxflux_testkit::Client;
use huxflux_web::Web;
use reqwest::Method;
use tokio::net::TcpListener;

use crate::support::World;

async fn client(world: &World, caller: Caller) -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (app, _) = routes().split_for_parts();
    let app = app.layer(Extension(caller)).layer(Extension(world.here.clone()));
    let app = app.with_state(Web::new(world.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    Client::new(&url, None)
}

#[tokio::test]
async fn only_the_user_gets_the_file_about_problems() {
    let world = World::new();
    let report = world.report(Hub);
    world.hub.write(move |tx| save_crash(tx, None, report)).await.unwrap();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    for (caller, status) in [(Caller::User, 200), (agent, 403)] {
        let client = client(&world, caller).await;
        let answer = client.request(Method::GET, "/v1/diagnostics").send().await.unwrap();
        assert_eq!(answer.status(), status);
        assert_eq!(answer.text().await.unwrap().contains("ended by signal 9"), status == 200);
    }
}
