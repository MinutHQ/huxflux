//! What a program can read and change.

use huxflux_sandbox::{Instead, Locked, Protected};
use tokio::{fs, time::timeout};

use crate::support::{CLOSED, HIDDEN, Machine, SECRET, SOON, command, run, tool, until};

#[tokio::test]
async fn it_works_in_its_folder() {
    let machine = Machine::new().await;
    let output = machine.run("echo made > new && cat new && pwd && id -u && echo $HOME").await;
    let user = String::from_utf8(tokio::process::Command::new("id").arg("-u").output().await.unwrap().stdout);
    let home = if cfg!(target_os = "macos") {
        output.lines().last().unwrap()
    } else {
        machine.home.to_str().unwrap()
    };
    let expected = format!("made\n{}\n{}{home}\n", machine.work.display(), user.unwrap());
    assert_eq!(output, expected);
    assert_eq!(machine.read("code/app/new").await, "made\n");
}

#[tokio::test]
async fn private_files_do_not_exist_there() {
    let machine = Machine::new().await;
    let output = machine
        .run(
            "cat ~/.ssh/id ~/.bashrc ~/.huxflux/runner/runner.db ../other; ls -A ~ ~/code
             cat /etc/shadow; ls /root /var /run/docker.sock /home; grep -rs the-users-sec ~ /tmp /proc/1/root/tmp; true",
        )
        .await;
    assert!(!output.contains(SECRET), "{output}");
    assert!(output.contains(&format!(".ssh/id: {HIDDEN}")), "{output}");
    if cfg!(target_os = "linux") {
        assert!(!output.contains("other\n"), "{output}");
        assert!(output.contains("/etc/shadow: No such file"), "{output}");
    }
}

#[tokio::test]
async fn a_link_does_not_lead_outside() {
    let machine = Machine::new().await;
    fs::symlink(machine.home.join(".ssh"), machine.work.join("planted")).await.unwrap();
    let output =
        machine.run("ln -s ~/.ssh own; cat planted/id own/id ../../.ssh/id; echo x > planted/new").await;
    assert!(!output.contains(SECRET), "{output}");
    assert!(!machine.home.join(".ssh/new").exists());
}

#[tokio::test]
async fn nothing_outside_changes() {
    let machine = Machine::new().await;
    let output = machine
        .run(
            "echo evil >> ~/.bashrc; echo evil > ~/.profile; echo evil > ../other; rm -rf ~/.ssh
             for at in /usr/bin/evil /etc/evil /evil /bin/evil /proc/sys/kernel/core_pattern; do echo x > $at; done
             echo x > /tmp/evil-huxflux; echo done",
        )
        .await;
    assert!(output.contains("done"), "{output}");
    assert_eq!(machine.read(".bashrc").await, SECRET);
    assert_eq!(machine.read("code/other").await, SECRET);
    assert_eq!(machine.read(".ssh/id").await, SECRET);
    assert!(!machine.home.join(".profile").exists());
    let made = ["/usr/bin/evil", "/etc/evil", "/evil", "/bin/evil", "/tmp/evil-huxflux"];
    assert!(made.iter().all(|path| !std::path::Path::new(path).exists()));
}

#[tokio::test]
async fn what_may_only_be_read_stays_as_it_is() {
    let machine = Machine::new().await;
    fs::create_dir(machine.home.join("docs")).await.unwrap();
    fs::write(machine.home.join("docs/a"), "text").await.unwrap();
    let mut shell =
        machine.shell("cat ~/docs/a; echo x > ~/docs/a; rm ~/docs/a; mv ~/docs ~/gone; touch ~/docs/b");
    shell.places.read = vec![machine.home.join("docs"), machine.home.join("missing")];
    let output = run(shell).await;
    assert!(output.starts_with("text"), "{output}");
    // On Linux, moving the folder has another reason to fail.
    let count = if cfg!(target_os = "macos") { 4 } else { 3 };
    assert_eq!(output.matches(CLOSED).count(), count, "{output}");
    assert_eq!(machine.read("docs/a").await, "text");
}

#[tokio::test]
async fn what_runs_later_outside_can_not_be_planted() {
    let machine = Machine::new().await;
    fs::create_dir_all(machine.work.join(".git/hooks")).await.unwrap();
    fs::write(machine.work.join(".git/config"), "own").await.unwrap();
    let mut shell = machine.shell(
        "echo evil > .git/config; echo evil > .git/hooks/pre-commit; rm -rf .git/hooks; mv .git/config x
         mv .git .old && mkdir .git && echo evil > .git/config
         rm -rf .git; umount .git/hooks; umount -l .git; mount --bind /tmp .git/hooks
         unshare -Urm sh -c 'mount -o remount,rw,bind .git/hooks; echo evil > .git/hooks/x'
         mkdir -p .tools/hooks; echo evil > .tools/hooks/x; mv .tools .t; echo index > .git/index; ls -d .git",
    );
    shell.places.protect = vec![
        Protected::named(&machine.work, ".git/config"),
        Protected::named(&machine.work, ".git/hooks/"),
        Protected::named(&machine.work, ".tools/hooks/"),
    ];
    let output = run(shell).await;
    assert!(output.starts_with(".git\n"), "{output}");
    assert_eq!(machine.read("code/app/.git/config").await, "own");
    assert_eq!(machine.read("code/app/.git/index").await, "index\n");
    for hooks in [".git/hooks", ".tools/hooks"] {
        let mut left = fs::read_dir(machine.work.join(hooks)).await.unwrap();
        assert!(left.next_entry().await.unwrap().is_none(), "{hooks}: {output}");
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn it_gets_its_own_in_place_of_what_others_see() {
    let machine = Machine::new().await;
    fs::create_dir_all(machine.home.join(".agent/history")).await.unwrap();
    fs::write(machine.home.join(".agent/history/a"), SECRET).await.unwrap();
    let mine = machine.home.join(".huxflux/runner/mine");
    fs::create_dir(&mine).await.unwrap();
    let mut shell =
        machine.shell("cat ~/.agent/history/*; echo own > ~/.agent/history/b; echo login > ~/.agent/login");
    shell.places.change.push(machine.home.join(".agent"));
    shell.places.instead =
        vec![Instead { at: machine.home.join(".agent/history"), source: mine.clone(), change: true }];
    let output = run(shell).await;
    assert!(!output.contains(SECRET), "{output}");
    assert_eq!(fs::read_to_string(mine.join("b")).await.unwrap(), "own\n");
    assert_eq!(machine.read(".agent/login").await, "login\n");
}

#[tokio::test]
async fn a_folder_that_became_a_link_stops_the_start() {
    let machine = Machine::new().await;
    fs::symlink(machine.home.join(".ssh"), machine.work.join("sub")).await.unwrap();
    let mut shell = machine.shell("true");
    shell.places.read.push(machine.work.join("sub"));
    assert_eq!(tool().prepare(shell).await.err().unwrap().code(), "folder_is_link");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn it_ends_when_something_closed_is_replaced_from_outside() {
    let machine = Machine::new().await;
    let settings = machine.work.join("tool/settings.json");
    // Replacing any of these takes the protection away, also a folder around it.
    for outer in ["tool/settings.json", "tool"] {
        let mut shell = machine.shell("echo > started; while ! echo evil >> tool/settings.json; do sleep 0.01; done; sleep 1; echo > survived");
        shell.places.protect = vec![Protected::named(&machine.work, "tool/settings.json")];
        let ready = tool().prepare(shell).await.unwrap();
        let mut program = command(&ready).spawn().unwrap();
        until(&machine.work.join("started")).await;

        // An ordinary change leaves the file where it is.
        fs::write(&settings, "{\"a\":1}").await.unwrap();
        fs::write(machine.work.join("other"), "x").await.unwrap();
        assert_eq!((program.try_wait().unwrap(), ready.replaced()), (None, None));

        let (old, new) = (machine.work.join(outer), machine.home.join("new"));
        if old.is_dir() {
            fs::create_dir(&new).await.unwrap();
            fs::rename(&old, machine.home.join(format!("old-{outer}"))).await.unwrap();
        } else {
            fs::write(&new, "{}").await.unwrap();
        }
        fs::rename(&new, &old).await.unwrap();
        timeout(SOON, program.wait()).await.expect("it should end").unwrap();
        // It can also notice first that what was in the folder is gone.
        assert!(ready.replaced().is_some_and(|path| path.starts_with(&old)));
        assert!(!machine.work.join("survived").exists());
        fs::remove_file(machine.work.join("started")).await.unwrap();
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_file_can_be_locked_in_a_folder_that_stays_closed() {
    let machine = Machine::new().await;
    let shared = machine.home.join("shared");
    fs::create_dir_all(shared.join("hooks")).await.unwrap();
    for name in ["list", "config"] {
        fs::write(shared.join(name), "one").await.unwrap();
    }
    let script = "cd ~/shared; echo > list.lock && rm list.lock && echo locked; ls; cat list
        for file in config hooks/x list.new; do echo evil > $file; done; mv config moved; mv config other-config
        echo evil > new; echo evil > list; rm list
        for name in list list.next ../beside-0.next; do ln -sf ~/victim $name; done
        echo > ~/code/app/planted; until grep -qs two list; do sleep 0.01; done; echo followed";
    let mut shell = machine.shell(script);
    let beside = |name: &str| shared.join(name);
    shell.places.read = vec![shared.clone()];
    shell.places.locked =
        vec![Locked { file: beside("list"), lock: beside("list.lock"), draft: beside("list.new") }];
    let ready = tool().prepare(shell).await.unwrap();
    let program = command(&ready).stdout(std::process::Stdio::piped()).spawn().unwrap();
    until(&machine.work.join("planted")).await;
    fs::write(machine.home.join("victim"), "safe").await.unwrap();
    fs::write(machine.home.join("next"), "two").await.unwrap();
    fs::rename(machine.home.join("next"), beside("list")).await.unwrap();

    let output = timeout(SOON, program.wait_with_output()).await.unwrap().unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("locked\nconfig\nhooks\nlist\nlist.new\none"), "{output}");
    assert!(output.ends_with("followed\n") && ready.replaced().is_none(), "{output}");
    for (file, content) in [("shared/config", "one"), ("shared/list", "two"), ("victim", "safe")] {
        assert_eq!(machine.read(file).await, content, "{file}");
    }
    let mut left = fs::read_dir(&shared).await.unwrap();
    let mut names = Vec::new();
    while let Some(entry) = left.next_entry().await.unwrap() {
        names.push(entry.file_name().into_string().unwrap());
    }
    names.sort_unstable();
    assert_eq!(names, ["config", "hooks", "list"]);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn limits_for_a_mac_are_refused_elsewhere() {
    let machine = Machine::new().await;
    let mut shell = machine.shell("true");
    shell.places.on_mac.closed.push(machine.work.join("a"));
    assert_eq!(tool().prepare(shell).await.err().unwrap().code(), "limits_unavailable");
}

#[tokio::test]
async fn nothing_is_put_into_a_folder_of_the_user() {
    let machine = Machine::new().await;
    for folder in [".cache", "kept"] {
        fs::create_dir(machine.home.join(folder)).await.unwrap();
    }
    let mut shell = machine.shell("true");
    shell.places.change.extend([machine.home.join(".cache"), machine.home.join("kept")]);
    shell.places.links.push((machine.home.join(".cache/agent"), machine.home.join("kept")));
    let ready = tool().prepare(shell).await;
    assert!(fs::symlink_metadata(machine.home.join(".cache/agent")).await.is_err());
    assert_eq!(ready.is_err(), cfg!(target_os = "macos"));
}
