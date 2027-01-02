//! Several people and an agent at once, with everything that can go wrong in between.

use crate::support::{Desk, Window};

fn does_anything(window: &Window, random: &mut fastrand::Rng) {
    let text = window.text();
    for _ in 0..random.usize(1..4) {
        let length = text.len_unicode();
        if length > 0 && random.u8(..3) == 0 {
            let at = random.usize(..length);
            text.delete(at, random.usize(1..=(length - at).min(6))).unwrap();
        } else {
            text.insert(random.usize(..=length), ["a", "ö🥾 ", "\n", "# ", "word "][random.usize(..5)])
                .unwrap();
        }
    }
    window.doc.commit();
}

async fn together(people: usize, seed: u64) {
    let mut random = fastrand::Rng::with_seed(seed);
    let mut desk = Desk::new().await;
    let mut windows = Vec::new();
    for number in 0..people {
        windows.push(desk.joins(&number.to_string()).await);
    }
    for _ in 0..people * 15 {
        let one = random.usize(..people);
        match random.u8(..20) {
            0..8 => does_anything(&windows[one], &mut random),
            8..13 if windows[one].connection.is_some() => windows[one].sends(&desk).await.unwrap(),
            8..13 => drop(windows[one].comes_back(&desk).await),
            13..16 => drop(windows[one].hears_all().await),
            16 => windows[one].loses_connection(),
            17 => desk.later(random.u64(1..90)).await,
            18 => {
                let base = desk.versions().await;
                let text = format!("From an agent.\n{}", desk.text(base).await);
                desk.agent_says(base, &text).await.unwrap();
            }
            _ => {
                desk.restarts();
                windows.iter_mut().for_each(Window::loses_connection);
            }
        }
    }
    for window in &mut windows {
        assert!(window.comes_back(&desk).await);
        window.sends(&desk).await.unwrap();
    }
    for window in &mut windows {
        window.hears_all().await;
    }
    desk.later(60).await;
    let end = desk.text(desk.versions().await).await;
    for window in &windows {
        assert_eq!(window.shows(), end, "{people} people, seed {seed}");
    }
}

#[tokio::test]
async fn two_people_end_up_with_what_is_saved() {
    for seed in 0..25 {
        together(2, seed).await;
    }
}

#[tokio::test]
async fn ten_people_end_up_with_what_is_saved() {
    for seed in 0..6 {
        together(10, seed).await;
    }
}
