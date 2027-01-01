#![expect(clippy::indexing_slicing, reason = "a failed test should stop here")]

use std::{path::Path, process::Stdio, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    fs,
    net::TcpStream,
    process::{Child, Command},
    time::{sleep, timeout},
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};

/// Chrome itself ignores `--load-extension` since version 137, so this has to be another build of it.
const BROWSERS: [&str; 2] = ["/usr/bin/chromium", "/opt/pw-browsers/chromium"];
const EXTENSION: &str = "chrome-extension://bkajgpkcfcejncaannaadflphlmfihkk";

/// A real browser with our extension, whose window is open in a tab. It ends with this.
pub struct Chromium {
    child: Child,
    line: WebSocketStream<TcpStream>,
    newest: u64,
    popup: String,
}

impl Chromium {
    /// Every name that ends in `.test` is this computer there.
    pub async fn open(user_home: &Path, extension: &Path) -> Self {
        let data = user_home.join(".config/chromium");
        let program = BROWSERS.iter().find(|path| Path::new(path).exists());
        let mut command = Command::new(program.expect("Chromium, which these tests need"));
        command
            // Only here: some computers don't let it make its own, and all pages are from these tests.
            .args(["--no-sandbox", "--headless=new", "--no-first-run", "--remote-debugging-port=0"])
            .args(["--host-resolver-rules=MAP *.test 127.0.0.1", "--disable-gpu", "--no-proxy-server"])
            .arg("--disable-background-networking")
            .arg(format!("--user-data-dir={}", data.display()))
            .arg(format!("--load-extension={}", extension.display()))
            .arg("about:blank")
            .env("HOME", user_home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let note = data.join("DevToolsActivePort");
        fs::remove_file(&note).await.ok();
        let child = command.spawn().unwrap();
        let text = async {
            loop {
                match fs::read_to_string(&note).await {
                    Ok(text) if text.lines().count() == 2 => return text,
                    _ => sleep(Duration::from_millis(20)).await,
                }
            }
        };
        let text = timeout(Duration::from_secs(15), text).await.expect("a browser");
        let (port, path) = text.split_once('\n').unwrap();
        let stream = TcpStream::connect(format!("127.0.0.1:{port}")).await.unwrap();
        let address = format!("ws://127.0.0.1:{port}{}", path.trim());
        let (line, _) = client_async(address, stream).await.unwrap();
        let mut open = Self { child, line, newest: 0, popup: String::new() };
        open.popup = open.opens(&format!("{EXTENSION}/popup.html")).await;
        // From then on, its script runs.
        open.shows("document.querySelector('#state')?.textContent ?? ''", "").await;
        open
    }

    pub async fn close(mut self) {
        self.child.kill().await.unwrap();
    }

    async fn asks(&mut self, session: Option<&str>, method: &str, params: Value) -> Value {
        self.newest += 1;
        let id = self.newest;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        self.line.send(Message::text(message.to_string())).await.unwrap();
        let answer = async {
            loop {
                let Message::Text(text) = self.line.next().await.unwrap().unwrap() else { continue };
                let mut answer: Value = serde_json::from_str(&text).unwrap();
                if answer["id"] == id {
                    assert!(answer.get("error").is_none(), "{method}: {answer}");
                    return answer["result"].take();
                }
            }
        };
        timeout(Duration::from_secs(10), answer).await.unwrap_or_else(|_| panic!("no answer to {method}"))
    }

    /// Opens a tab as the user would, and returns what `runs` needs.
    pub async fn opens(&mut self, address: &str) -> String {
        let made = self.asks(None, "Target.createTarget", json!({ "url": address })).await;
        self.attaches(&made["targetId"]).await
    }

    async fn attaches(&mut self, target: &Value) -> String {
        let params = json!({ "targetId": target, "flatten": true });
        self.asks(None, "Target.attachToTarget", params).await["sessionId"].as_str().unwrap().to_owned()
    }

    pub async fn runs(&mut self, tab: &str, script: &str) -> Value {
        let params = json!({
            "expression": script, "awaitPromise": true, "returnByValue": true, "userGesture": true,
        });
        self.asks(Some(tab), "Runtime.evaluate", params).await["result"]["value"].take()
    }

    /// The addresses of all tabs, except for the extension's own.
    pub async fn tabs(&mut self) -> Vec<String> {
        let found = self.asks(None, "Target.getTargets", json!({})).await;
        let pages = found["targetInfos"].as_array().unwrap().iter().filter(|target| target["type"] == "page");
        let addresses = pages.map(|target| target["url"].as_str().unwrap().to_owned());
        let mut addresses: Vec<_> = addresses.filter(|url| !url.starts_with(EXTENSION)).collect();
        addresses.sort();
        addresses
    }

    /// The tab that shows this address, for what the user does in it.
    pub async fn finds(&mut self, address: &str) -> String {
        let found = self.asks(None, "Target.getTargets", json!({})).await;
        let targets = found["targetInfos"].as_array().unwrap();
        let target = targets.iter().find(|target| target["url"] == address && target["type"] == "page");
        let id = target.unwrap_or_else(|| panic!("no {address} in {targets:?}"))["targetId"].clone();
        self.attaches(&id).await
    }

    pub async fn popup(&mut self, script: &str) -> Value {
        let popup = self.popup.clone();
        self.runs(&popup, script).await
    }

    /// Waits until the extension's window says this.
    pub async fn reads(&mut self, text: &str) {
        self.shows("document.body?.innerText ?? ''", text).await;
    }

    /// Waits until this is there and has the text.
    async fn shows(&mut self, script: &str, text: &str) {
        let mut shown = String::new();
        for _ in 0..200 {
            self.popup(script).await.as_str().unwrap_or_default().clone_into(&mut shown);
            if !shown.is_empty() && shown.contains(text) {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("no \"{text}\" in: {shown}");
    }

    pub async fn types_code(&mut self, code: &str) {
        let code = json!(code);
        self.popup(&format!(
            "document.querySelector('input').value = {code}; document.querySelector('form').requestSubmit()"
        ))
        .await;
    }

    pub async fn clicks(&mut self, button: &str) {
        self.reads(button).await;
        let button = json!(button);
        let script = format!(
            "(async () => {{ [...document.querySelectorAll('li button')].find((one) => one.textContent === {button}).click(); \
             await new Promise((done) => setTimeout(done, 100)) }})()"
        );
        self.popup(&script).await;
    }
}
