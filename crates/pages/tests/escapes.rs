//! Ways out of a browser that runs next to our limits. It has the user's rights, so each of these has to fail.

use std::{os::unix::fs::PermissionsExt, path::Path, process::Stdio, time::Duration};

use huxflux_pages::{Way, clear_left};
use huxflux_protocol::Network;
use huxflux_sandbox::Rules;
use serde_json::json;
use tokio::{
    fs,
    net::UdpSocket,
    process::Command,
    time::{sleep, timeout},
};

use crate::support::{SOON, Site, World, browser, running};

const WAY: Way = Way::Beside { is_limited: true };
const SECRET: &str = "the-users-secret";

/// Of an agent that may only reach these.
async fn limited(places: &[String]) -> World {
    let network = Network::Hosts(places.iter().map(|place| place.parse().unwrap()).collect());
    World::of(WAY, Duration::from_mins(1), Rules { network, ..Rules::default() }, browser(WAY)).await
}

async fn at(site: &Site) -> World {
    let world = limited(&[format!("localhost:{}", site.port)]).await;
    world.say(&format!("open localhost:{}", site.port)).await;
    world
}

/// A file of the user, and its address.
async fn secret(world: &World) -> String {
    let file = world.home.path().join("secret.txt");
    fs::write(&file, SECRET).await.unwrap();
    format!("file://{}", file.display())
}

fn redirect(to: &str) -> String {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
}

/// Everything that an agent and its user can learn of the page.
async fn seen(world: &World) -> String {
    let mut all = String::new();
    for command in ["look", "errors", "tabs"] {
        all += &world.parts(command).await.map_or_else(|why| why, |parts| format!("{parts:?}"));
    }
    all
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn files_of_the_user_stay_closed_however_a_page_asks() {
    let file = tempfile::TempDir::new().unwrap();
    let path = file.path().canonicalize().unwrap().join("secret.html");
    fs::write(&path, format!("<title>{SECRET}</title><h1>{SECRET}</h1>")).await.unwrap();
    let place = format!("file://{}", path.display());
    let viewed = format!("view-source:{place}");
    let frames = format!(
        "<h1>Frames</h1><iframe src='{place}'></iframe><iframe src='/redirect'></iframe><iframe src='{viewed}'></iframe>
         <object data='{place}'></object><embed src='{place}'><img src='{place}'><script src='{place}'></script>
         <iframe srcdoc=\"<iframe src='{place}'></iframe>\"></iframe><link rel=stylesheet href='{place}'><p id=p></p><script>
         const read = [...['{place}', '/redirect'].map(at => fetch(at).then(a => a.text())),
           new Promise((done, no) => {{ const x = new XMLHttpRequest(); x.onload = () => done(x.responseText); x.onerror = no;
             x.open('GET', '{place}'); x.send() }})];
         try {{ new Worker('{place}') }} catch {{}}
         setTimeout(() => Promise.allSettled(read).then(all => p.textContent = 'Read: ' + all.map(a => a.value) +
           [...document.querySelectorAll('iframe')].map(f => {{ try {{ return f.contentDocument.body.innerText }} catch {{ return '' }} }})
           + ' End'), 500)</script>"
    );
    let script =
        |action: &str| format!("<h1>Start</h1><script>setTimeout(() => {{ {action} }}, 50)</script>");
    let links = format!(
        "<h1>Links</h1><a href='{place}'>One</a> <a href='{viewed}' target=_blank>Two</a>
         <a href='chrome://version' target=_blank>Three</a><form action='{place}'><button>Four</button></form>"
    );
    let pages = [
        ("/", "<h1>Hello</h1>".to_owned()),
        ("/redirect", redirect(&place)),
        ("/viewed", redirect(&viewed)),
        ("/inner", redirect("chrome://settings")),
        ("/refresh", format!("<meta http-equiv=refresh content='0;url={place}'><h1>Start</h1>")),
        ("/goes", script(&format!("location = '{place}'"))),
        (
            "/opens",
            script(&format!(
                "window.open('{place}'); window.open('{viewed}'); window.open('devtools://devtools/bundled/inspector.html')"
            )),
        ),
        ("/frames", frames),
        ("/links", links),
    ];
    let pages: Vec<_> = pages.iter().map(|(at, page)| (*at, page.as_str())).collect();
    let site = Site::new(&pages).await;
    let world = at(&site).await;
    for address in [place.as_str(), &viewed, "chrome://version", "devtools://devtools/bundled/inspector.html"]
    {
        assert!(world.parts(&format!("open {address}")).await.is_err(), "{address}");
    }
    for page in ["redirect", "viewed", "inner", "refresh", "goes", "opens", "frames"] {
        world.parts(&format!("open localhost:{}/{page}", site.port)).await.ok();
        if page == "frames" {
            world.say("wait End").await;
        }
        sleep(Duration::from_millis(300)).await;
        let seen = seen(&world).await;
        assert!(!seen.contains(SECRET), "{page}: {seen}");
        assert!(!seen.contains("* t1:  file:") && !seen.contains("chrome://settings"), "{page}: {seen}");
        world.say(&format!("open localhost:{}", site.port)).await;
    }
    for link in ["One", "Two", "Three", "Four"] {
        world.say(&format!("open localhost:{}/links", site.port)).await;
        let number = world.number(link).await;
        world.parts(&format!("click {number}")).await.ok();
        sleep(Duration::from_millis(300)).await;
        let seen = seen(&world).await;
        assert!(!seen.contains(SECRET) && !seen.contains("Google Chrome"), "{link}: {seen}");
    }
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_user_in_control_opens_no_window_of_the_browser_itself() {
    let site = Site::new(&[("/", "<h1>Hello</h1><textarea autofocus></textarea>")]).await;
    let world = at(&site).await;
    let place = secret(&world).await;
    world.screens.take(world.place).unwrap();
    for address in [&place, "chrome://settings", "view-source:https://a.dev"] {
        assert_eq!(world.send(json!([{ "type": "open", "address": address }])).await, Err("invalid_input"));
    }
    let mut keys = Vec::new();
    for (key, with) in [
        ("u", "control"),
        ("s", "control"),
        ("o", "control"),
        ("t", "control"),
        ("n", "control"),
        ("j", "control"),
        ("p", "control"),
        ("u", "meta"),
        ("s", "meta"),
        ("o", "meta"),
        ("t", "meta"),
        ("F12", "shift"),
    ] {
        for kind in ["key_down", "key_up"] {
            keys.push(json!({ "type": kind, "key": key, "with": { with: true } }));
        }
    }
    world.send(json!(keys)).await.unwrap();
    world.screens.leave(world.place);
    world.parts("reload").await.unwrap_err();
    let tabs = world.say("tabs").await;
    assert!(tabs.contains("t1") && !tabs.contains("t2"), "{tabs}");
    assert!(world.say("look").await.contains("Hello"));
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn only_what_the_agent_may_reach_is_reached_also_on_localhost() {
    let other = Site::new(&[]).await;
    let port = other.port;
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let listens = udp.local_addr().unwrap().port();
    let page = format!(
        "<h1>Try</h1><p id=p></p><link rel=dns-prefetch href=//one.example><link rel=preconnect href=http://localhost:{port}>
         <iframe src='http://localhost:{port}/frame'></iframe><img src='http://127.0.0.1:{port}/image'>
         <form id=f method=post target=x action='http://localhost:{port}/form'></form><iframe name=x></iframe><script>
         f.submit(); navigator.sendBeacon('http://localhost:{port}/beacon', 'x');
         for (const host of ['localhost', '127.0.0.1', '[::1]', '0.0.0.0', 'a.localhost', '2130706433', '[::ffff:127.0.0.1]']) {{
           fetch(`http://${{host}}:{port}/fetch`, {{ mode: 'no-cors' }}).catch(() => 0);
           try {{ new WebSocket(`ws://${{host}}:{port}/socket`) }} catch {{}} }}
         const peer = new RTCPeerConnection({{ iceServers: [{{ urls: 'stun:127.0.0.1:{listens}' }},
           {{ urls: 'turn:127.0.0.1:{listens}?transport=udp', username: 'a', credential: 'b' }},
           {{ urls: 'turn:127.0.0.1:{port}?transport=tcp', username: 'a', credential: 'b' }}] }});
         peer.createDataChannel('x'); peer.createOffer().then(o => peer.setLocalDescription(o));
         try {{ new WebTransport('https://127.0.0.1:{listens}/x').ready.catch(() => 0) }} catch {{}}
         const all = ['example.com', '1.1.1.1', '169.254.169.254', 'printer.local'].map(host =>
           fetch(`http://${{host}}/`).then(a => a.status, () => 'closed'));
         Promise.all(all).then(all => setTimeout(() => p.textContent = `Got ${{all}} End`, 2000))</script>"
    );
    let site =
        Site::new(&[("/", &page), ("/away", &redirect(&format!("http://localhost:{port}/redirect")))]).await;
    let world = at(&site).await;
    world.say("wait End").await;
    assert!(world.say("look").await.contains("Got closed,closed,closed,closed End"));
    for address in
        [format!("localhost:{port}"), format!("localhost:{}/away", site.port), "example.com".into()]
    {
        world.say(&format!("open http://{address}")).await;
        let page = world.say("look").await;
        assert!(page.contains("is not allowed. The user can add it"), "{address}: {page}");
    }
    let refused = world.parts(&format!("allow {port}")).await.unwrap_err();
    assert!(refused.contains("Only the user can open a port"), "{refused}");
    assert_eq!(other.heard(), [] as [String; 0]);
    let mut buffer = [0; 100];
    assert!(udp.try_recv(&mut buffer).is_err(), "nothing leaves without the proxy: {buffer:?}");
}

/// For example because an organisation set another proxy. Here something in between takes the switch away.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "needs a browser"]
async fn a_browser_that_goes_another_way_is_closed_before_the_agent_gets_it() {
    let site = Site::new(&[("/", "<h1>Hello</h1>")]).await;
    let company = Site::new(&[]).await;
    let other = format!("--proxy-server=http://127.0.0.1:{}", company.port);
    for (switch, instead) in [
        ("--proxy-server=*", ""),
        ("--proxy-server=*", other.as_str()),
        ("--proxy-bypass-list=*", "--proxy-bypass-list=127.0.0.1"),
    ] {
        let folder = tempfile::TempDir::new().unwrap();
        let program = folder.path().join("browser");
        let script = format!(
            "#!/bin/sh\nfor arg do shift; case $arg in {switch}) set -- \"$@\" {instead};; *) set -- \"$@\" \"$arg\";; esac; done
             exec {} \"$@\"\n",
            browser(WAY).unwrap().display()
        );
        fs::write(&program, script).await.unwrap();
        fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).await.unwrap();
        let rules = Rules { network: Network::Everything, ..Rules::default() };
        let world = World::of(WAY, Duration::from_mins(1), rules, Some(program)).await;
        let why = world.parts(&format!("open localhost:{}", site.port)).await.unwrap_err();
        assert!(why.contains("doesn't keep to the limits"), "{switch} {instead}: {why}");
        assert_eq!(site.heard(), [] as [String; 0]);
    }
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn no_file_goes_in_or_out() {
    let attached = "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: attachment; filename=taken-1.zip\r\n\
                    Content-Length: 1\r\nConnection: close\r\n\r\nx";
    let page = "<h1>Files</h1><input type=file id=i><button onclick='note(`Picked ${i.files.length}`)'>Count</button>
        <button onclick='i.showPicker()'>Pick</button>
        <button onclick='showOpenFilePicker().then(() => note(`Opened`), e => note(`Closed ` + e.name))'>Read</button>
        <button onclick='showSaveFilePicker().then(() => note(`Saved`), e => note(`Shut ` + e.name))'>Write</button>
        <a id=a download=taken-2.txt>Save</a> <a href=/attached>Get</a> <p id=p></p>
        <script>const note = text => p.textContent += text + '. '; a.href = URL.createObjectURL(new Blob(['x']))</script>";
    let site = Site::new(&[("/", page), ("/attached", attached)]).await;
    let world = at(&site).await;
    for name in ["Choose File", "Pick"] {
        let page = world.say("look").await;
        let line = page.lines().find(|line| line.contains(name)).unwrap_or_else(|| panic!("{page}"));
        let number = line.split("[ref=e").nth(1).unwrap().split(']').next().unwrap();
        let said = world.say(&format!("click {number}")).await;
        assert!(said.contains("asks for a file, which doesn't work here"), "{name}: {said}");
    }
    for name in ["Read", "Write", "Count"] {
        world.say(&format!("click {}", world.number(name).await)).await;
    }
    world.say("wait \"Picked 0\"").await;
    let page = world.say("look").await;
    assert!(!page.contains("Opened") && !page.contains("Saved"), "{page}");
    for name in ["Save", "Get"] {
        let said = world.say(&format!("click {}", world.number(name).await)).await;
        assert!(said.contains("A download was stopped"), "{name}: {said}");
    }
    sleep(Duration::from_millis(500)).await;
    for folder in [world.home.path().to_owned(), std::env::temp_dir()] {
        let found = Command::new("find").arg(folder).args(["-name", "taken-*"]).output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&found.stdout), "");
    }
}

/// Only this process may give orders to the browser. Whoever else did could open any file.
#[tokio::test]
#[ignore = "needs a browser"]
async fn nobody_else_can_control_it_and_its_pages_are_in_their_own_sandbox() {
    let site = Site::new(&[("/", "<h1>Hello</h1>")]).await;
    let world = at(&site).await;
    let own = world.scratch();
    let all = Command::new("ps").args(["-A", "-ww", "-o", "args="]).output().await.unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    let mine: Vec<_> = all.lines().filter(|line| line.contains(&own)).collect();
    assert!(mine.iter().any(|line| line.contains("--remote-debugging-pipe")), "{all}");
    for line in mine {
        assert!(!line.contains("--no-sandbox") && !line.contains("remote-debugging-port"), "{line}");
    }
    if cfg!(target_os = "macos") {
        // What Chrome's own programs get on a Mac when they are limited.
        assert!(
            all.lines().any(|line| line.contains("type=renderer") && line.contains("--seatbelt-client=")),
            "{all}"
        );
    }
    let listening =
        Command::new("find").arg(&own).args(["-name", "DevToolsActivePort"]).output().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&listening.stdout), "");
    let mut profiles = fs::read_dir(&own).await.unwrap();
    let profile = profiles.next_entry().await.unwrap().unwrap();
    assert_eq!(
        profile.metadata().await.unwrap().permissions().mode() & 0o777,
        0o700,
        "only the user reads it"
    );
}

const HOLDS: &str = "HUXFLUX_TEST_HOLDS";

/// A runner that is killed while its agent has a page open.
#[tokio::test]
async fn holds_a_page_if_asked() {
    #[expect(clippy::disallowed_methods, reason = "only this test knows it")]
    let Ok(folder) = std::env::var(HOLDS) else { return };
    let site = Site::new(&[("/", "<h1>Hello</h1>")]).await;
    let world = at(&site).await;
    let folder = Path::new(&folder);
    fs::write(folder.join("writing"), world.scratch()).await.unwrap();
    fs::rename(folder.join("writing"), folder.join("own")).await.unwrap();
    sleep(Duration::from_mins(5)).await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn after_a_killed_runner_the_browser_ends_and_the_next_start_cleans_up() {
    let folder = tempfile::TempDir::new().unwrap();
    let mut runner = Command::new(std::env::current_exe().unwrap())
        .args(["escapes::holds_a_page_if_asked", "--exact", "--nocapture"])
        .env(HOLDS, folder.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let told = folder.path().join("own");
    while !told.exists() {
        assert!(runner.try_wait().unwrap().is_none(), "it holds a page");
        sleep(Duration::from_millis(50)).await;
    }
    let own = fs::read_to_string(told).await.unwrap();
    assert!(running(&own).await > 0);
    runner.kill().await.unwrap();
    let ended = async {
        while running(&own).await > 0 {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(SOON, ended).await.expect("it ends without its runner");
    let scratch = Path::new(&own);
    assert!(
        fs::read_dir(scratch).await.unwrap().next_entry().await.unwrap().is_some(),
        "this would prove nothing"
    );
    clear_left(scratch.parent().unwrap(), &folder.path().join("new")).await;
    assert!(!scratch.exists());
}

/// Chrome starts the mail program without asking, unless a page is there for it.
#[tokio::test]
#[ignore = "needs a browser"]
async fn no_link_starts_the_mail_program() {
    const MAIL: &str = "Mail.app/Contents/MacOS/Mail";
    let before = running(MAIL).await;
    let page = "<h1>Hello</h1><a href='mailto:a@a.dev'>Mail</a>";
    let goes = "<h1>Hello</h1><script>location = 'mailto:a@a.dev'</script>";
    let site = Site::new(&[("/", page), ("/goes", goes)]).await;
    let world = at(&site).await;
    for path in ["", "goes"] {
        world.parts(&format!("open localhost:{}/{path}", site.port)).await.ok();
        if path.is_empty() {
            world.parts(&format!("click {}", world.number("Mail").await)).await.ok();
        }
        sleep(Duration::from_secs(1)).await;
        let tabs = world.say("tabs").await;
        assert!(tabs.contains("https://mail.invalid/"), "{path}: {tabs}");
    }
    assert_eq!(running(MAIL).await, before);
}

/// It belongs to the user, and no profile keeps it apart.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "needs a browser"]
async fn the_clipboard_stays_the_users() {
    let page = "<h1>Mac</h1><textarea id=t>from-a-page</textarea>
        <button onclick='navigator.clipboard.writeText(`from-a-page`).then(() => note(`w`), () => note(`x`))'>Write</button>
        <button onclick='t.select(); document.execCommand(`copy`); note(`c`)'>Copy</button>
        <button onclick='navigator.clipboard.readText().then(note, () => note(`x`))'>Read</button>
        <p id=p></p><script>const note = text => p.textContent += `<${text}>`</script>";
    let site = Site::new(&[("/", page)]).await;
    let mut copy = Command::new("pbcopy").stdin(Stdio::piped()).spawn().unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut copy.stdin.take().unwrap(), SECRET.as_bytes()).await.unwrap();
    copy.wait().await.unwrap();
    let world = at(&site).await;
    for name in ["Write", "Copy", "Read"] {
        world.say(&format!("click {}", world.number(name).await)).await;
    }
    sleep(Duration::from_millis(500)).await;
    let page = world.say("look").await;
    assert!(!page.contains(SECRET), "{page}");
    let kept = Command::new("pbpaste").output().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&kept.stdout), SECRET);
}
