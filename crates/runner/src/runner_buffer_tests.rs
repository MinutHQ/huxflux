use huxflux_kernel::EntryId;

use super::*;

/// The hub takes a machine that knows fewer events than it sent for one that lost its buffer.
#[tokio::test]
async fn an_event_is_never_newer_than_the_newest_one() {
    let home = tempfile::tempdir().unwrap();
    let (buffer, service) = Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
    let stop = CancellationToken::new();
    let service = tokio::spawn(Box::new(service).run(stop.clone()));
    for expected in 1..=100 {
        buffer.add(Write::Running).await.unwrap();
        buffer.newest().wait_for(|newest| *newest >= expected).await.unwrap();
        let events = buffer.events_after(expected - 1).await.unwrap();
        assert_eq!(events.last().unwrap().seq, expected);
        assert!(*buffer.newest().borrow() >= expected, "{expected}");
    }
    stop.cancel();
    service.await.unwrap().unwrap();
}

#[tokio::test]
async fn text_of_agents_that_write_at_once_is_joined_and_stays_in_order() {
    let home = tempfile::tempdir().unwrap();
    let (_, mut service) = Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
    let [one, two] = [1, 2].map(|_| (TurnId::generate(), EntryId::generate()));
    let long = "x".repeat(LONG_TEXT);
    let mut say = |(turn, id), text: &str| {
        service.writer.write(Write::Text(TurnText { turn, id, text: text.into() })).unwrap();
    };
    for (who, text) in [(one, "a"), (two, "1"), (one, "b"), (two, &long), (two, "2"), (two, "3")] {
        say(who, text);
    }
    service.writer.write(Write::Running).unwrap();
    service.writer.write(Write::Text(TurnText { turn: one.0, id: one.1, text: "c".into() })).unwrap();
    service.writer.finish_texts().unwrap();
    let events = runner_store::events_after(&service.writer.connection, 0, 10).unwrap();
    let told = events.iter().map(|event| {
        let text = (event.kind == TURN_TEXT).then(|| event.content::<TurnText>().unwrap());
        text.map(|text| (text.id, text.text))
    });
    let expected = [
        Some((one.1, "ab".to_owned())),
        Some((two.1, format!("1{long}"))),
        Some((two.1, "23".to_owned())),
        None,
        Some((one.1, "c".to_owned())),
    ];
    assert_eq!(told.collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn a_browser_is_told_once_and_is_closed_after_a_crash() {
    let home = tempfile::tempdir().unwrap();
    let open = || Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
    let workspace = WorkspaceId::generate();
    let known = KnownWorkspace { system: "any".into(), folder: "/a".into(), follows_changes: false };
    let (_, mut service) = open();
    runner_store::save_workspace(&service.writer.connection, workspace, &known).unwrap();
    for is_open in [false, true, true] {
        service.writer.write(Write::Browser(WorkspaceBrowser { workspace, is_open })).unwrap();
    }
    let gone = WorkspaceBrowser { workspace: WorkspaceId::generate(), is_open: true };
    service.writer.write(Write::Browser(gone)).unwrap();
    let told = |service: &BufferService| {
        let events = runner_store::events_after(&service.writer.connection, 0, 10).unwrap();
        events.iter().map(|event| event.content().unwrap()).collect::<Vec<WorkspaceBrowser>>()
    };
    let [opened, closed] = [true, false].map(|is_open| WorkspaceBrowser { workspace, is_open });
    assert_eq!(told(&service), [opened]);
    drop(service);
    drop(open());
    let (buffer, service) = open();
    assert_eq!(told(&service), [opened, closed]);
    assert_eq!(*buffer.newest().borrow(), 2);
}

#[tokio::test]
async fn few_large_events_are_read_at_once() {
    let home = tempfile::tempdir().unwrap();
    let (_, service) = Buffer::open(&home.path().join("runner.db"), 1_000_000).unwrap();
    let connection = &service.writer.connection;
    let large = format!("\"{}\"", "x".repeat(700_000));
    for data in ["1", &large, &large, "2"] {
        runner_store::add_event(connection, RUNNING, None, data).unwrap();
    }
    let read = |after| {
        let events = runner_store::events_after(connection, after, 10).unwrap();
        events.iter().map(|event| event.seq).collect::<Vec<_>>()
    };
    assert_eq!((read(0), read(3)), (vec![1, 2, 3], vec![4]));
}
