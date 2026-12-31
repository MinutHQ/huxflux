use std::{sync::Arc, time::Duration};

use huxflux_kernel::{ClientId, WorkspaceId};
use huxflux_live::{AT_ONCE, LONGEST_WAIT, Screens, VIEWER_LASTS};
use huxflux_protocol::{ScreenDialog, ScreenPlace, ScreenState, WatchScreen};
use tokio::time::{Instant, advance, sleep, timeout};

use crate::{MOMENT, World, picture, shown};

#[tokio::test(start_paused = true)]
async fn a_slow_viewer_skips_pictures_and_holds_nobody_up() {
    let (world, slow, fast) = (World::new(), ClientId::generate(), ClientId::generate());
    let mut known = world.watch(slow, None).await.number;
    let first = known;
    for number in 0..100 {
        world.session.shows(picture(&number.to_string()));
        let seen = world.watch(fast, Some(known)).await;
        assert_eq!(shown(&seen), number.to_string());
        known = seen.number;
    }
    let seen = world.watch(slow, Some(first)).await;
    assert_eq!((shown(&seen), seen.number), ("99", known));
}

#[tokio::test(start_paused = true)]
async fn a_picture_is_sent_once_and_other_news_without_it() {
    let (world, client) = (World::new(), ClientId::generate());
    world.session.shows(picture("one"));
    let first = world.watch(client, None).await;
    assert_eq!(shown(&first), "one");

    world.session.agent_did("click e7".into());
    let second = world.watch(client, Some(first.number)).await;
    assert_eq!((second.action.as_deref(), shown(&second)), (Some("click e7"), ""));

    let asked = Instant::now();
    let same = world.watch(client, Some(second.number)).await;
    assert_eq!((same.number, shown(&same), asked.elapsed()), (second.number, "", LONGEST_WAIT));
}

#[tokio::test(start_paused = true)]
async fn news_end_the_wait() {
    let world = Arc::new(World::new());
    let known = world.watch(ClientId::generate(), None).await.number;
    let other = Arc::clone(&world);
    let waiting = tokio::spawn(async move { other.watch(ClientId::generate(), Some(known)).await });
    sleep(MOMENT).await;
    let asked = Instant::now();
    world.session.is_at("https://a.dev/".into());
    assert_eq!(waiting.await.unwrap().address.as_deref(), Some("https://a.dev/"));
    assert_eq!(asked.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_taken_while_nobody_watches() {
    let world = World::new();
    assert!(timeout(VIEWER_LASTS, world.session.until_watched()).await.is_err());
    world.watch(ClientId::generate(), None).await;
    world.session.until_watched().await;
    advance(VIEWER_LASTS / 2).await;
    world.watch(ClientId::generate(), None).await;
    let asked = Instant::now();
    world.session.until_left().await;
    assert_eq!(asked.elapsed().as_secs(), VIEWER_LASTS.as_secs());
    assert!(timeout(MOMENT, world.session.until_watched()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_machine_shows_only_a_few_at_once() {
    let screens = Screens::default();
    let watch = async |workspace: WorkspaceId, client: ClientId| {
        let place = ScreenPlace { workspace, client };
        screens.watch(WatchScreen { place, after: None, wait_ms: 0 }).await
    };
    let workspaces = [WorkspaceId::generate(), WorkspaceId::generate()];
    let sessions = workspaces.map(|workspace| screens.open(workspace, "Not yet."));
    let clients: Vec<_> = (0..=AT_ONCE).map(|_| ClientId::generate()).collect();
    for (number, client) in clients[..AT_ONCE].iter().enumerate() {
        watch(workspaces[number % 2], *client).await.unwrap();
    }
    let late = clients[AT_ONCE];
    let refused = watch(workspaces[0], late).await.unwrap_err();
    assert_eq!(refused.code(), "too_many_viewers");
    let refused = screens.take(ScreenPlace { workspace: workspaces[0], client: late }).unwrap_err();
    assert_eq!(refused.code(), "too_many_viewers");
    watch(workspaces[0], clients[0]).await.unwrap();

    advance(VIEWER_LASTS).await;
    watch(workspaces[0], late).await.unwrap();
    drop(sessions);
}

#[tokio::test(start_paused = true)]
async fn without_a_screen_a_client_hears_why_and_is_kept_waiting() {
    let world = World::new();
    let client = ClientId::generate();
    let before = world.watch(client, None).await.number;
    world.session.stops(ScreenState::Failed, "It crashed.");
    let failed = world.watch(client, Some(before)).await;
    assert_eq!((failed.state, failed.reason.as_deref()), (ScreenState::Failed, Some("It crashed.")));

    let World { screens, session, workspace } = world;
    drop(session);
    let place = ScreenPlace { workspace, client };
    let watch = |after| screens.watch(WatchScreen { place, after, wait_ms: 60_000 });
    let gone = watch(Some(failed.number)).await.unwrap();
    assert_eq!((gone.state, gone.number), (ScreenState::Stopped, 0));
    let asked = Instant::now();
    watch(Some(0)).await.unwrap();
    assert_eq!(asked.elapsed(), LONGEST_WAIT);
    // Its numbers are newer than those of the one before, so nobody misses the first picture.
    sleep(MOMENT).await;
    let session = screens.open(workspace, "Not yet.");
    session.shows(picture("new"));
    assert_eq!(shown(&watch(Some(0)).await.unwrap()), "new");
}

#[tokio::test(start_paused = true)]
async fn who_does_not_watch_can_know_whether_it_is_open() {
    let World { screens, session, workspace } = World::new();
    let mut is_open = session.is_open();
    assert!(*is_open.borrow_and_update() && screens.is_open(workspace));
    session.cannot_be_shown("No pictures.");
    assert!(screens.is_open(workspace), "the agent still has it");
    session.stops(ScreenState::Stopped, "Closed.");
    assert!(!*is_open.borrow_and_update() && !screens.is_open(workspace));

    // The newest one counts, also when the older one ends later.
    session.runs();
    let newer = screens.open(workspace, "Nothing is open.");
    assert!(!screens.is_open(workspace));
    newer.runs();
    session.stops(ScreenState::Stopped, "Closed.");
    drop(session);
    assert!(screens.is_open(workspace) && is_open.changed().await.is_ok());
    assert!(is_open.changed().await.is_err(), "it ends with its session");
}

#[tokio::test(start_paused = true)]
async fn a_dialog_goes_with_its_browser() {
    let world = World::new();
    let client = ClientId::generate();
    let dialog = ScreenDialog { message: "Sure?".into(), wants_text: false };
    world.session.asks(Some(dialog.clone()));
    let seen = world.watch(client, None).await;
    assert_eq!(seen.dialog.as_ref(), Some(&dialog));
    world.session.asks(Some(dialog));
    assert_eq!(world.watch(client, None).await.number, seen.number, "nothing new");
    world.session.stops(ScreenState::Stopped, "Closed.");
    assert_eq!(world.watch(client, None).await.dialog, None);
}
