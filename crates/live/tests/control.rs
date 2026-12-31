use std::{sync::Arc, time::Duration};

use huxflux_kernel::{ClientId, Error};
use huxflux_live::{CONTROL_LASTS, VIEWER_LASTS};
use huxflux_protocol::{Control, ScreenInput, ScreenState, Typed, UseScreen};
use tokio::{
    sync::mpsc,
    task::yield_now,
    time::{Instant, sleep, timeout},
};

use crate::{MOMENT, World};

const PATIENCE: Duration = Duration::from_secs(30);

fn text(text: &str) -> Vec<ScreenInput> {
    vec![ScreenInput::Text { text: Typed(text.into()) }]
}

impl World {
    fn take(&self, client: ClientId) {
        self.screens.take(self.place(client)).unwrap();
    }

    async fn send(&self, client: ClientId, inputs: Vec<ScreenInput>) -> Result<(), &'static str> {
        let place = self.place(client);
        self.screens.send(UseScreen { place, inputs }).await.map_err(|error| error.code())
    }

    async fn agent_waits(&self) -> Result<bool, &'static str> {
        self.session.agents_turn(PATIENCE).await.map(|turn| turn.was_used).map_err(|error| error.code())
    }
}

/// Passes everything on, and says what it was.
fn does_what_it_is_told(world: &Arc<World>) -> mpsc::Receiver<Vec<ScreenInput>> {
    let (done, all) = mpsc::channel(8);
    let world = Arc::clone(world);
    tokio::spawn(async move {
        while let Some(inputs) = world.session.next_inputs().await {
            done.send(inputs.inputs.clone()).await.unwrap();
            inputs.sent();
        }
    });
    all
}

#[tokio::test(start_paused = true)]
async fn only_who_has_control_can_use_it() {
    let world = Arc::new(World::new());
    let mut done = does_what_it_is_told(&world);
    let (phone, desktop) = (ClientId::generate(), ClientId::generate());
    assert_eq!(world.send(phone, text("a")).await, Err("not_in_control"));
    world.take(phone);
    world.send(phone, text("b")).await.unwrap();
    assert_eq!(world.watch(phone, None).await.control, Control::You);
    assert_eq!(world.watch(desktop, None).await.control, Control::AnotherClient);

    // The last one wins, and the other hears of it.
    world.take(desktop);
    assert_eq!(world.send(phone, text("c")).await, Err("not_in_control"));
    world.screens.leave(world.place(phone));
    world.send(desktop, text("d")).await.unwrap();
    world.screens.leave(world.place(desktop));
    assert_eq!(world.send(desktop, text("e")).await, Err("not_in_control"));
    assert_eq!(world.watch(phone, None).await.control, Control::Agent);
    assert_eq!((done.recv().await, done.recv().await), (Some(text("b")), Some(text("d"))));
    assert!(done.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn of_two_who_take_it_at_once_one_has_it() {
    let world = Arc::new(World::new());
    let clients = [ClientId::generate(), ClientId::generate()];
    let taking = clients.map(|client| {
        let world = Arc::clone(&world);
        tokio::spawn(async move { world.take(client) })
    });
    for one in taking {
        one.await.unwrap();
    }
    let [one, other] = clients.map(|client| world.watch(client, None));
    let mut seen = [one.await.control, other.await.control];
    seen.sort_by_key(|control| *control == Control::You);
    assert_eq!(seen, [Control::AnotherClient, Control::You]);
}

#[tokio::test(start_paused = true)]
async fn the_agent_waits_a_while_and_then_hears_why() {
    let (world, client) = (Arc::new(World::new()), ClientId::generate());
    assert_eq!(world.agent_waits().await, Ok(false));
    world.take(client);
    let asked = Instant::now();
    assert_eq!(world.agent_waits().await, Err("used_by_user"));
    assert_eq!(asked.elapsed().as_secs(), PATIENCE.as_secs());

    let other = Arc::clone(&world);
    let waiting = tokio::spawn(async move { other.agent_waits().await });
    sleep(MOMENT).await;
    assert!(!waiting.is_finished());
    world.screens.leave(world.place(client));
    assert_eq!(waiting.await.unwrap(), Ok(true), "it hears that somebody used it");
    assert_eq!(world.agent_waits().await, Ok(false), "once");
}

#[tokio::test(start_paused = true)]
async fn the_user_and_the_agent_never_act_at_once() {
    let (world, client) = (Arc::new(World::new()), ClientId::generate());
    let mut done = does_what_it_is_told(&world);
    let turn = world.session.agents_turn(PATIENCE).await.unwrap();
    world.take(client);
    assert_eq!(world.send(client, text("early")).await, Err("screen_busy"));
    let sending = async {
        let other = Arc::clone(&world);
        let sent = tokio::spawn(async move { other.send(client, text("then")).await });
        sleep(MOMENT).await;
        assert!(done.try_recv().is_err());
        drop(turn);
        sent.await.unwrap()
    };
    sending.await.unwrap();
    assert_eq!(done.recv().await, Some(text("then")));

    // An agent that waited for its turn doesn't get it if somebody was faster.
    let turn = {
        world.screens.leave(world.place(client));
        world.session.agents_turn(PATIENCE).await.unwrap()
    };
    let other = Arc::clone(&world);
    let next = tokio::spawn(async move { other.agent_waits().await });
    sleep(MOMENT).await;
    world.take(client);
    drop(turn);
    yield_now().await;
    sleep(MOMENT).await;
    assert!(!next.is_finished());
}

#[tokio::test(start_paused = true)]
async fn what_still_waits_is_not_done_after_another_client_took_it() {
    let (world, client) = (Arc::new(World::new()), ClientId::generate());
    let mut done = does_what_it_is_told(&world);
    let turn = world.session.agents_turn(PATIENCE).await.unwrap();
    world.take(client);
    let other = Arc::clone(&world);
    let waiting = tokio::spawn(async move { other.send(client, text("late")).await });
    sleep(MOMENT).await;
    world.take(ClientId::generate());
    drop(turn);
    assert_eq!(waiting.await.unwrap(), Err("not_in_control"));
    assert!(done.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn control_goes_back_when_the_client_disappears() {
    let (world, client) = (World::new(), ClientId::generate());
    world.take(client);
    // As long as it looks, it keeps it, also without doing anything.
    let mut known = 0;
    for _ in 0..30 {
        known = world.watch(client, Some(known)).await.number;
    }
    assert_eq!(world.agent_waits().await, Err("used_by_user"));
    let rest = CONTROL_LASTS.checked_sub(PATIENCE).unwrap();
    let waited = timeout(rest, world.session.agents_turn(CONTROL_LASTS)).await;
    assert!(waited.unwrap().unwrap().was_used);
    assert_eq!(world.watch(ClientId::generate(), None).await.control, Control::Agent);
    assert_eq!(world.send(client, text("late")).await, Err("not_in_control"));
    assert!(CONTROL_LASTS > VIEWER_LASTS);
}

#[tokio::test(start_paused = true)]
async fn an_input_that_failed_is_not_done_later() {
    let (world, client) = (World::new(), ClientId::generate());
    world.take(client);
    assert_eq!(world.send(client, text("lost")).await, Err("screen_not_ready"));
    let late = timeout(MOMENT, world.session.next_inputs()).await;
    assert!(late.is_err() || late.unwrap().unwrap().is_too_late());
}

#[tokio::test(start_paused = true)]
async fn what_is_not_there_can_not_be_taken_and_ends_control() {
    let (world, client) = (World::new(), ClientId::generate());
    world.take(client);
    world.session.stops(ScreenState::Stopped, "Closed.");
    assert_eq!(world.watch(client, None).await.control, Control::Agent);
    assert_eq!(world.agent_waits().await, Ok(false));
    assert_eq!(world.screens.take(world.place(client)).unwrap_err().code(), "screen_not_ready");
}

#[tokio::test(start_paused = true)]
async fn a_client_hears_why_something_was_refused() {
    let world = Arc::new(World::new());
    let phone = ClientId::generate();
    world.take(phone);
    let refusing = async {
        world.session.next_inputs().await.unwrap().refused(Error::conflict("screen_busy", "Not now."));
    };
    let (sent, ()) = tokio::join!(world.send(phone, vec![ScreenInput::Back]), refusing);
    assert_eq!(sent, Err("screen_busy"));
}
