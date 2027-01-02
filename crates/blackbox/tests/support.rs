use std::path::Path;

use huxflux_blackbox::{About, Blackbox, Crash};
use huxflux_protocol::{CrashEnd, CrashedPart};

pub(crate) const NOW: i64 = 1_767_268_800_000;

pub(crate) fn blackbox(home: &Path) -> Blackbox {
    let about = About {
        computer: "desk".into(),
        version: "1.2.3".into(),
        system: "Linux, x86_64".into(),
        user_home: Some("/home/annalena".into()),
    };
    Blackbox::new(home, about)
}

pub(crate) fn crash(part: CrashedPart, at_ms: i64) -> Crash {
    let ended = CrashEnd { code: Some(1), signal: None, text: "ended with code 1".into() };
    Crash { part, plugin: None, at_ms, ended, process: None, log: vec![] }
}
