//! The process of a browser, with a shell in place of the browser: as if a page had broken out of it.

use std::process::Stdio;

use huxflux_protocol::Network;
use huxflux_sandbox::{Back, Localhost, Ready, Restricted, Rules};
use tokio::{
    process::Child,
    sync::watch,
    time::{sleep, timeout},
};

use crate::{
    network::Server,
    support::{Machine, SECRET, SOON, command, run, tool},
};

/// An agent with a program that answers on port 3000.
struct Agent {
    ready: Ready,
    _child: Child,
}

impl Agent {
    async fn new(machine: &Machine, says: &str) -> Self {
        let script = format!(
            "mkdir /tmp/site; echo {says} > /tmp/site/index.html; cd /tmp/site; touch {says}
             exec python3 -m http.server 3000 --bind 127.0.0.1"
        );
        let ready = tool().prepare(Restricted { back: true, ..machine.shell(&script) }).await.unwrap();
        let child = command(&ready).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        Self { ready, _child: child }
    }

    fn back(&self) -> Back {
        self.ready.back.clone().unwrap()
    }
}

async fn browser(machine: &Machine, localhost: Localhost, hub: u16, script: &str) -> String {
    let (_keep, localhost) = watch::channel(localhost);
    let rules = Rules {
        network: Network::Everything,
        hub: Some(("127.0.0.1".into(), hub)),
        localhost: Some(localhost),
        ..Rules::default()
    };
    if let Err(why) = tool().check_for_browsers().await {
        panic!("Browsers can't be tested here, which is not a pass. {why}");
    }
    let mut shell = machine.shell(script);
    shell.places.change = Vec::new();
    shell.folder = "/tmp".into();
    run(Restricted { rules, makes_sandboxes: true, ..shell }).await
}

const GET: &str = "get() { curl -s -m 9 --noproxy '' -w ' %{http_code}\\n' \"$@\"; }\n";

#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn it_reaches_the_programs_of_its_own_agent_and_no_others() {
    let (machine, server) = (Machine::new().await, Server::start().await);
    let (own, _other) = tokio::join!(Agent::new(&machine, "own"), Agent::new(&machine, "other"));
    let script = format!(
        "{GET}get localhost:3000; get app.localhost:3000; get 127.0.0.1:3000 -p
         for port in {} 47128 47129 3001; do get localhost:$port; done
         for host in 169.254.169.254 metadata.google.internal 10.0.0.1 [fd00:ec2::254] 0.0.0.0:{}; do
           get http://$host/ | grep -c ' 403\\| 502'; done
         curl -s -m 5 --noproxy '*' http://127.0.0.1:{}/ || echo nothing",
        server.port, server.port, server.port
    );
    let ask = || browser(&machine, Localhost::Of(own.back()), 1, &script);
    let waiting = async {
        loop {
            let said = ask().await;
            if said.starts_with("own") {
                return said;
            }
            sleep(SOON / 100).await;
        }
    };
    let said = timeout(SOON, waiting).await.unwrap();
    assert!(said.starts_with("own\n 200\nown\n 200\nown\n 200\n"), "{said}");
    assert_eq!(said.matches("belongs to Huxflux. 403").count(), 2, "{said}");
    assert_eq!(said.matches("has no program that answers. 502").count(), 2, "{said}");
    assert!(said.ends_with("1\n1\n1\n1\n1\nnothing\n"), "{said}");
    assert_eq!(server.heard(), Vec::<String>::new());
}

#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn without_limits_for_the_agent_only_named_ports_are_open_and_never_the_hub() {
    let machine = Machine::new().await;
    let (named, other, hub) = tokio::join!(Server::start(), Server::start(), Server::start());
    let script =
        format!("{GET}for port in {} {} {}; do get localhost:$port; done", named.port, other.port, hub.port);
    let open = Localhost::Here([named.port, hub.port].into());
    let said = browser(&machine, open, hub.port, &script).await;
    assert!(said.starts_with("reached 200\n"), "{said}");
    assert_eq!(said.matches(" 403").count(), 2, "{said}");
    assert_eq!((other.heard().len(), hub.heard().len()), (0, 0));
}

/// It can make namespaces, unlike an agent. That must not undo what is read-only or missing.
#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn it_sees_nothing_of_the_user_also_with_namespaces_of_its_own() {
    let machine = Machine::new().await;
    let script = format!(
        "id -u; grep CapEff /proc/self/status; ls -A ~
         cat {home}/.ssh/id {home}/code/other {home}/code/app/* 2>&1 | grep -c 'No such file'
         unshare --user --map-root-user --mount --pid --fork sh -c '
           echo made; mount -o remount,rw /usr; mount -o remount,rw /; touch /usr/x /x && echo CHANGED
           cat {home}/.ssh/id; umount -l /tmp; umount -l {home}; ls -A {home}' 2>/dev/null
         ls /proc | grep -c '^[0-9]'",
        home = machine.home.display()
    );
    let said = browser(&machine, Localhost::Closed, 1, &script).await;
    let lines: Vec<_> = said.lines().collect();
    assert_eq!(lines[..5], ["1000", "CapEff:\t0000000000000000", ".huxflux", "3", "made"], "{said}");
    assert!(!said.contains(SECRET) && !said.contains("CHANGED") && !said.contains("code"), "{said}");
    assert!(lines.last().unwrap().parse::<u32>().unwrap() < 9, "only its own processes: {said}");
}
