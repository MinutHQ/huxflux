//! The example hub as people start it.

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};

use huxflux_testkit::Client;

pub(crate) struct Program {
    hub: Child,
    /// The `export` lines that it printed.
    pub(crate) exports: Vec<(String, String)>,
}

impl Program {
    pub(crate) fn start(more: &[&str]) -> Self {
        Self::start_in(&std::env::temp_dir(), more)
    }

    fn start_in(temporary: &Path, more: &[&str]) -> Self {
        let mut hub = Command::new(env!("CARGO_BIN_EXE_huxflux-example"))
            .env("TMPDIR", temporary)
            .args(["--away", "--listen", "127.0.0.1:0"])
            .args(more)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(hub.stdout.take().unwrap()).lines().map(Result::unwrap);
        let exports = lines
            .take_while(|line| !line.starts_with("End it"))
            .filter_map(|line| {
                let (name, value) = line.strip_prefix("export ")?.split_once('=')?;
                Some((name.to_owned(), value.trim_matches('\'').to_owned()))
            })
            .collect();
        Self { hub, exports }
    }

    pub(crate) fn value(&self, name: &str) -> String {
        self.exports.iter().find(|(known, _)| known == name).unwrap().1.clone()
    }

    pub(crate) fn client(&self) -> Client {
        Client::new(&self.value("HUB"), Some(self.value("LOCAL_TOKEN")))
    }
}

/// As with Ctrl+C, so that it deletes its folder.
impl Drop for Program {
    fn drop(&mut self) {
        Command::new("kill").args(["-INT", &self.hub.id().to_string()]).status().ok();
        self.hub.wait().ok();
    }
}

#[test]
fn it_starts_where_the_temporary_folder_is_a_link_as_on_a_mac() {
    let folder = tempfile::tempdir().unwrap();
    let (real, link) = (folder.path().join("real"), folder.path().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let program = Program::start_in(&link, &["--empty"]);
    assert!(program.value("HUB").starts_with("http://127.0.0.1:"));
    drop(program);
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0, "nothing is left");
}
