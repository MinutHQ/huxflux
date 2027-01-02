use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Every file in a folder, by its path there.
fn files(folder: &Path) -> BTreeMap<PathBuf, String> {
    let mut all = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for one in fs::read_dir(next).unwrap() {
            let path = one.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = fs::read_to_string(&path).unwrap();
                all.insert(path.strip_prefix(folder).unwrap().to_owned(), text);
            }
        }
    }
    all
}

#[test]
fn the_example_data_is_what_the_hub_answers_today() {
    let folder = tempfile::tempdir().unwrap();
    let made = Command::new(env!("CARGO_BIN_EXE_huxflux-example"))
        .args(["--as-before", "--record"])
        .arg(folder.path())
        .output()
        .unwrap();
    let again = "If that is right, run `cargo run -p huxflux-example -- --record crates/example/data`, and look at \
                 what has changed.";
    assert!(made.status.success(), "{}\n{again}", String::from_utf8_lossy(&made.stderr));
    let (mut now, mut before) =
        (files(folder.path()), files(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/data"))));
    // Not for apps. It also has how often the hub asks for something by itself, which time can change.
    let steps = Path::new("steps.json");
    assert!(now.remove(steps).is_some() && before.remove(steps).is_some());
    let differ = |path: &&PathBuf| now.get(*path) != before.get(*path);
    let different: Vec<_> = now.keys().chain(before.keys()).filter(differ).collect();
    assert!(different.is_empty(), "{different:?} are different now. {again}");
}
