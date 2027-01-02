//! Plays the day, to record it or to go on from its end.

use std::{net::SocketAddr, path::Path, time::Duration};

use huxflux_store::Clock;
use jiff::Timestamp;
use tokio::signal::unix::{SignalKind, signal};

use crate::{
    example_away,
    example_clean::Folder,
    example_hub::{Example, pace},
    example_recording::Recording,
    example_story::{Settled, Story},
    example_updates::{self, Updating},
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
    // Without limits, because what a computer says about them isn't the same everywhere.
    let example = Example::start(folder, ([127, 0, 0, 1], 0).into(), clock.clone(), None, false).await?;
    write_files(folder)?;
    let mut story = Story::new(&example, steps).await;
    tell(&mut story).await?;
    let recording = Recording {
        folder: folder.path().to_string_lossy().into_owned(),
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

pub(crate) struct Play {
    pub(crate) listen: SocketAddr,
    pub(crate) away: bool,
    pub(crate) empty: bool,
    pub(crate) updates: Option<u64>,
}

/// Until the user stops it.
pub(crate) async fn play(folder: &Folder, options: Play) -> anyhow::Result<()> {
    let Play { listen, away, empty, updates } = options;
    // The story ends now, and time goes on from there.
    let clock =
        if empty { Clock::default() } else { Clock::stopped_at(Timestamp::now().checked_sub(length()?)?) };
    let (updating, asked) = if let Some(seconds) = updates {
        Some(Updating::new(folder.path(), clock.clone(), Duration::from_secs(seconds)).await).unzip()
    } else {
        (None, None)
    };
    let mut example = Example::start(folder, listen, clock.clone(), updating.clone(), true).await?;
    write_files(folder)?;
    if !empty {
        tell(&mut Story::new(&example, serde_json::from_str(STEPS)?).await).await?;
        std::fs::remove_dir(pace(&example.folder))?;
        clock.follow_real_time();
    }
    if let Some(updating) = &updating {
        example_updates::prepare(&example, updating).await;
    }
    let away = if away { Some(example_away::phone(&example).await?) } else { None };
    println!("The example hub is ready. Copy these lines into another terminal:\n");
    println!("export HUB=http://{}\nexport LOCAL_TOKEN={}", example.address, example.token);
    if let Some((phone, link)) = &away {
        println!("export AWAY={}\nexport LINK='{link}'", phone.url);
    }
    println!("export MACHINE={}", example.machine);
    // Before the line below: until someone listens, Ctrl+C ends the program and leaves the folder behind.
    let mut ctrl_c = signal(SignalKind::interrupt())?;
    println!("\nEnd it with Ctrl+C.");
    if let (Some(updating), Some(asked)) = (updating, asked) {
        tokio::select! {
            _ = ctrl_c.recv() => {}
            failed = example_updates::play(&mut example, &updating, asked) => failed?,
        }
    } else {
        ctrl_c.recv().await;
    }
    drop(away);
    example.stop().await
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
