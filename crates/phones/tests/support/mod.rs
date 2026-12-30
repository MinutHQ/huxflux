mod platform;

use std::{path::PathBuf, time::Duration};

use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rsa::{KeyPair, KeySize},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::NotificationId;
use huxflux_notifications::{Content, Failure, Way};
use huxflux_phones::{Apps, Clock, Limits, Phones, Secret, Settings, serve};
use huxflux_push::{HubKey, WebPush};
use huxflux_testkit::Device;
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{fs, net::TcpListener};

pub(crate) use platform::{Platform, parts};

pub(crate) const SOON: Duration = Duration::from_secs(20);
pub(crate) const APP: &str = "com.example.app";
pub(crate) const SECRET: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The publisher's push service, with an Apple and a Google of its own.
pub(crate) struct World {
    pub(crate) apple: Platform,
    pub(crate) sandbox: Platform,
    pub(crate) google: Platform,
    pub(crate) url: String,
    pub(crate) clock: Clock,
    pub(crate) http: Client,
    pub(crate) folder: TempDir,
    pub(crate) phones: Phones,
}

/// A hub that sends to a phone.
pub(crate) struct Pair {
    pub(crate) hub: WebPush,
    pub(crate) device: Device,
    pub(crate) endpoint: String,
}

fn pem(der: &[u8]) -> String {
    let text = BASE64_STANDARD.encode(der);
    let lines: Vec<_> = text.as_bytes().chunks(64).map(|line| str::from_utf8(line).unwrap()).collect();
    format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", lines.join("\n"))
}

pub(crate) fn hub() -> WebPush {
    WebPush::new(HubKey::new(&HubKey::generate().unwrap(), "https://example.com").unwrap()).unwrap()
}

pub(crate) fn show(id: NotificationId, text: &str) -> Content {
    Content::Show { id, title: "ann".into(), text: text.into(), count: 1, notices: Vec::new() }
}

pub(crate) fn token(number: u8) -> String {
    format!("{number:02x}").repeat(32)
}

impl World {
    pub(crate) async fn start() -> Self {
        Self::with(Limits::default()).await
    }

    pub(crate) async fn with(limits: Limits) -> Self {
        let (apple, sandbox, google) =
            (Platform::start().await, Platform::start().await, Platform::start().await);
        let folder = TempDir::new().unwrap();
        let rsa = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let rsa: Pkcs8V1Der<'_> = rsa.as_der().unwrap();
        let account = json!({
            "project_id": "example", "client_email": "push@example.com", "private_key": pem(rsa.as_ref()),
            "token_uri": format!("{}/token", google.url),
        });
        let write = async |name: &str, text: String| {
            fs::write(folder.path().join(name), text).await.unwrap();
        };
        write("account.json", account.to_string()).await;
        write("apple.p8", pem(&HubKey::generate().unwrap())).await;
        write("sandbox.p8", pem(&HubKey::generate().unwrap())).await;
        let apps = json!([
            { "platform": "apple", "app": APP, "key_file": "apple.p8", "key_id": "KEY1", "team_id": "TEAM",
              "service": apple.url },
            { "platform": "apple", "app": APP, "sandbox": true, "key_file": "sandbox.p8", "key_id": "KEY2",
              "team_id": "TEAM", "service": sandbox.url },
            { "platform": "google", "app": APP, "key_file": "account.json", "service": google.url },
        ]);
        write("apps.json", apps.to_string()).await;
        let clock = Clock::default();
        let (url, phones) = run(folder.path().into(), limits, clock.clone()).await;
        let http = Client::builder().no_proxy().build().unwrap();
        Self { apple, sandbox, google, url, clock, http, folder, phones }
    }

    /// What comes next only has what is in the file.
    pub(crate) async fn restart(&mut self) {
        (self.url, self.phones) = run(self.folder.path().into(), Limits::default(), self.clock.clone()).await;
    }

    pub(crate) async fn register(&self, phone: Value, key: &str) -> Response {
        let mut body = json!({ "app": APP, "hub_key": key });
        body.as_object_mut().unwrap().extend(phone.as_object().unwrap().clone());
        self.http.post(format!("{}/v1/phones", self.url)).json(&body).send().await.unwrap()
    }

    pub(crate) async fn pair(&self, phone: Value) -> Pair {
        let (hub, device) = (hub(), Device::new());
        let answer = self.register(phone, &hub.public_key().unwrap()).await;
        assert_eq!(answer.status(), StatusCode::CREATED);
        let answer: Value = answer.json().await.unwrap();
        Pair { hub, device, endpoint: answer["endpoint"].as_str().unwrap().into() }
    }

    pub(crate) async fn iphone(&self, number: u8) -> Pair {
        self.pair(json!({ "platform": "apple", "token": token(number) })).await
    }

    /// Asks without a signature, because the hub signs with the real time and not with the clock of the test.
    pub(crate) async fn knows(&self, pair: &Pair) -> bool {
        let mut encrypted = vec![0; 200];
        encrypted[20] = 65;
        let request = self.http.post(&pair.endpoint).header("content-encoding", "aes128gcm");
        request.header("ttl", "60").body(encrypted).send().await.unwrap().status() == StatusCode::FORBIDDEN
    }

    pub(crate) async fn android(&self) -> Pair {
        self.pair(json!({ "platform": "google", "token": "google-token-of-a-phone:1_2" })).await
    }

    /// Everything that the program has written to its disk.
    pub(crate) async fn saved(&self) -> Vec<u8> {
        let mut saved = Vec::new();
        for name in ["push.db", "push.db-wal"] {
            saved.extend(fs::read(self.folder.path().join(name)).await.unwrap_or_default());
        }
        saved
    }
}

async fn run(folder: PathBuf, limits: Limits, clock: Clock) -> (String, Phones) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let settings = Settings {
        url: url.parse().unwrap(),
        apps: Apps::read(&folder.join("apps.json")).await.unwrap(),
        secret: Secret::new(SECRET).unwrap(),
        file: folder.join("push.db"),
        limits,
        clock,
    };
    let phones = Phones::open(settings).await.unwrap();
    let serving = serve(listener, phones.clone(), std::future::pending());
    tokio::spawn(async move { serving.await.unwrap() });
    (url, phones)
}

impl Pair {
    pub(crate) async fn send(&self, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let address = self.hub.accept(self.device.subscription(&self.endpoint)).unwrap().saved;
        self.hub.send(&address, id, content).await
    }

    pub(crate) async fn show(&self) -> Result<(), Failure> {
        let id = NotificationId::generate();
        self.send(id, &show(id, "Which one?")).await
    }

    pub(crate) async fn take_back(&self) -> Result<(), Failure> {
        let id = NotificationId::generate();
        self.send(id, &Content::TakeBack { id }).await
    }

    /// What the app makes of the encrypted text that it got.
    pub(crate) fn read(&self, content: &Value) -> Value {
        let content = base64::prelude::BASE64_URL_SAFE_NO_PAD.decode(content.as_str().unwrap()).unwrap();
        self.device.decrypt(&content)
    }
}

/// What the hub does next.
pub(crate) fn outcome(result: Result<(), Failure>) -> String {
    let Err(failure) = result else {
        return "sent".into();
    };
    match failure {
        Failure::Gone => "gone".into(),
        Failure::Later { after_ms, .. } => {
            format!("again after {}", after_ms.unwrap_or_default() / 1000)
        }
        Failure::Skipped { .. } => "skipped".into(),
        Failure::Refused { .. } => "given up".into(),
    }
}
