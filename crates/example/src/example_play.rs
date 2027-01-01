//! Plays the day, to record it or to go on from its end.

use std::{net::SocketAddr, path::Path, time::Duration};

use huxflux_store::Clock;
use huxflux_testkit::OtherSystem;
use jiff::Timestamp;

use crate::{
    example_away,
    example_clean::Folder,
    example_hub::{Example, LINKS_CLIENT, pace},
    example_recording::Recording,
    example_story::{Settled, Story},
};

const STORY: [&str; 2] = [include_str!("../story/day.txt"), include_str!("../story/full.txt")];
const MAP: &[u8] = include_bytes!("../story/map.png");
const STEPS: &str = include_str!("../data/steps.json");
/// Of the recorded day.
const START: &str = "2026-03-02T07:00:00Z";

/// Without an earlier recording, it first finds out what follows from each step, by waiting until nothing more comes.
/// That takes long enough for the hub to do things by itself, so what it does then isn't the recording yet.
pub(crate) async fn record(folder: &Folder, to: &Path, as_before: bool) -> anyhow::Result<()> {
    let steps =
        if as_before { serde_json::from_str(STEPS)? } else { record_once(folder, None, Vec::new()).await? };
    record_once(folder, Some(to), steps).await.map(|_| ())
}

async fn record_once(
    folder: &Folder,
    to: Option<&Path>,
    steps: Vec<Settled>,
) -> anyhow::Result<Vec<Settled>> {
    let (begun, clock) = (Timestamp::now(), Clock::stopped_at(START.parse()?));
    let example = Example::start(folder, ([127, 0, 0, 1], 0).into(), clock.clone()).await?;
    write_files(folder)?;
    let mut story = Story::new(&example, steps).await;
    tell(&mut story).await?;
    let recording = Recording {
        folder: folder.path().to_string_lossy().into_owned(),
        other: example.other.url.clone(),
        recorded_after_ms: begun.as_millisecond() - 1000,
        story_ends_ms: clock.now().as_millisecond(),
    };
    if let Some(to) = to {
        recording.write(&story, to)?;
    }
    let settled = std::mem::take(&mut story.settled);
    drop(story);
    example.stop().await?;
    folder.empty()?;
    Ok(settled)
}

/// Until the user stops it.
pub(crate) async fn play(folder: &Folder, listen: SocketAddr, away: bool, empty: bool) -> anyhow::Result<()> {
    let example = if empty {
        let example = Example::start(folder, listen, Clock::default()).await?;
        write_files(folder)?;
        example
    } else {
        after_the_day(folder, listen).await?
    };
    let away = if away { Some(example_away::phone(&example).await?) } else { None };
    // The story has linked its own already.
    let other = OtherSystem::start(LINKS_CLIENT).await;
    other.is_called("Fabrikam");
    println!("The example hub is ready. Copy these lines into another terminal:\n");
    println!("export HUB=http://{}\nexport LOCAL_TOKEN={}", example.address, example.token);
    if let Some((phone, link)) = &away {
        println!("export AWAY={}\nexport LINK='{link}'", phone.url);
    }
    println!("export MACHINE={}\nexport OTHER={}", example.machine, other.url);
    // It only listens once it was asked, and someone can press the keys as soon as they read that they can.
    let mut ended = std::pin::pin!(tokio::signal::ctrl_c());
    let is_over = tokio::select! {
        biased;
        over = &mut ended => over.map(|()| true)?,
        () = std::future::ready(()) => false,
    };
    println!("\nEnd it with Ctrl+C.");
    if !is_over {
        ended.await?;
    }
    drop(away);
    example.stop().await
}

async fn after_the_day(folder: &Folder, listen: SocketAddr) -> anyhow::Result<Example> {
    // The story ends now, and time goes on from there.
    let clock = Clock::stopped_at(Timestamp::now().checked_sub(length()?)?);
    let example = Example::start(folder, listen, clock.clone()).await?;
    write_files(folder)?;
    tell(&mut Story::new(&example, serde_json::from_str(STEPS)?).await).await?;
    std::fs::remove_dir(pace(&example.folder))?;
    clock.follow_real_time();
    Ok(example)
}

async fn tell(story: &mut Story<'_>) -> anyhow::Result<()> {
    for part in STORY {
        story.tell(part).await?;
    }
    Ok(())
}

fn length() -> anyhow::Result<Duration> {
    let mut length = Duration::ZERO;
    for line in STORY.iter().flat_map(|part| part.lines()) {
        match line.split_once(' ') {
            Some(("minutes", minutes)) => length += Duration::from_mins(minutes.parse()?),
            Some(("seconds", seconds)) => length += Duration::from_secs(seconds.parse()?),
            _ => {}
        }
    }
    Ok(length)
}

/// What the user and the agents show.
fn write_files(folder: &Folder) -> anyhow::Result<()> {
    let story = folder.path().join("story");
    std::fs::create_dir(&story)?;
    std::fs::write(story.join("map.png"), MAP)?;
    Ok(())
}
