//! Vercel Sandbox on this computer. Each sandbox is a folder, and its commands are real processes. The answers have the
//! form that Vercel's own client expects.

use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use tempfile::TempDir;

pub(crate) const TOKEN: &str = "vercel-token";
pub(crate) const PROJECT: &str = "prj_mine";

/// What goes wrong with one request.
#[derive(Clone, Debug)]
pub(crate) enum Fault {
    /// It is done, but the answer doesn't arrive.
    Lost,
    Garbage,
    /// With the seconds to wait.
    Status(u16, Option<&'static str>),
}

pub(crate) struct Sandbox {
    pub(crate) folder: TempDir,
    pub(crate) status: &'static str,
    /// Counts up, because each start is a new machine.
    pub(crate) session: usize,
    pub(crate) started: i64,
    pub(crate) lasts: i64,
    pub(crate) next_lasts: i64,
    pub(crate) tags: Value,
    /// Of the machine that runs.
    pub(crate) policy: Value,
    pub(crate) next_policy: Value,
    /// How often it says that it still ends.
    ending: usize,
    processes: Vec<std::process::Child>,
    pub(crate) made_with: Value,
}

#[derive(Default)]
pub(crate) struct Known {
    pub(crate) sandboxes: BTreeMap<String, Sandbox>,
    /// For the next requests to a path that contains this.
    faults: VecDeque<(&'static str, Fault)>,
    pub(crate) requests: Vec<String>,
    /// Other sandboxes take this long to end.
    pub(crate) slow_end: usize,
}

#[derive(Clone)]
pub(crate) struct Server {
    pub(crate) address: String,
    known: Arc<Mutex<Known>>,
}

type Said = (u16, Value);

impl Sandbox {
    fn end(&mut self) {
        for mut process in self.processes.drain(..) {
            #[expect(clippy::disallowed_methods, reason = "the server's answer is made in one go")]
            Command::new("kill").args(["-KILL", "--", &format!("-{}", process.id())]).status().unwrap();
            process.wait().unwrap();
        }
    }

    fn resume(&mut self) {
        self.session += 1;
        self.status = "running";
        self.started = now();
        self.lasts = self.next_lasts;
        self.policy = self.next_policy.clone();
    }

    fn change(&mut self, change: &Value) {
        for (field, value) in change.as_object().unwrap() {
            match field.as_str() {
                "networkPolicy" => self.next_policy = checked(value),
                "timeout" => self.next_lasts = value.as_i64().unwrap(),
                "tags" => self.tags = value.clone(),
                _ => {}
            }
        }
    }

    fn cwd(&self) -> &Path {
        self.folder.path()
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.cwd().join(".huxflux-run").join(name)
    }

    fn told(&self, name: &str) -> Value {
        json!({
            "sandbox": {
                "name": name, "persistent": true, "status": self.status, "createdAt": 5,
                "statusUpdatedAt": self.started, "tags": self.tags,
                "currentSessionId": format!("sess_{name}_{}", self.session),
            },
            "session": {
                "id": format!("sess_{name}_{}", self.session), "cwd": self.cwd(), "status": self.status,
                "requestedAt": self.started, "startedAt": self.started, "timeout": self.lasts,
            },
            "routes": [],
        })
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        self.end();
    }
}

pub(crate) fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

/// As the client's own check: a mode, or names with rules.
fn checked(policy: &Value) -> Value {
    let mode = policy["mode"].as_str();
    assert!(
        mode.is_some_and(|mode| mode == "allow-all" || mode == "deny-all") || policy["allow"].is_object()
    );
    policy.clone()
}

impl Server {
    pub(crate) async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = Self { address, known: Arc::default() };
        let app = axum::Router::new().fallback(answer).with_state(server.clone());
        let app = app.layer(axum::extract::DefaultBodyLimit::disable());
        tokio::spawn(async move { axum::serve(listener, app).await });
        server
    }

    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap()
    }

    /// The next request to a path with `part` in it goes wrong. `None` fits every path.
    pub(crate) fn fail(&self, part: &'static str, fault: Fault) {
        self.known().faults.push_back((part, fault));
    }

    /// The only one.
    pub(crate) fn only<T>(&self, look: impl FnOnce(&mut Sandbox) -> T) -> T {
        let mut known = self.known();
        assert_eq!(known.sandboxes.len(), 1);
        look(known.sandboxes.values_mut().next().unwrap())
    }

    /// Those since the last call, without what follows the names.
    pub(crate) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.known().requests)
    }
}

async fn answer(
    State(server): State<Server>,
    method: axum::http::Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Commands wait for processes.
    let done = tokio::task::spawn_blocking(move || {
        let mut known = server.known();
        let path = uri.path().to_owned();
        known.requests.push(format!("{method} {}", path.replace("/v2/sandboxes", "").replace("/v3/", "")));
        let place = known.faults.iter().position(|(part, _)| path.contains(part));
        let fault = place.and_then(|place| known.faults.remove(place)).map(|(_, fault)| fault);
        if let Some(Fault::Status(status, wait)) = fault {
            let error = json!({ "error": { "code": "broken", "message": "Something is wrong." } });
            let answer = (StatusCode::from_u16(status).unwrap(), error.to_string());
            return match wait {
                Some(seconds) => ([(RETRY_AFTER, seconds)], answer).into_response(),
                None => answer.into_response(),
            };
        }
        let query = uri.query().unwrap_or_default().as_bytes();
        let query = url::form_urlencoded::parse(query).into_owned().collect();
        let (status, said) = known.answer(method.as_str(), &path, &query, &headers, &body);
        let status = StatusCode::from_u16(status).unwrap();
        match fault {
            Some(Fault::Lost) => {
                let cut = futures_util::stream::iter([Err::<Bytes, _>(std::io::Error::other("cut"))]);
                Body::from_stream(cut).into_response()
            }
            Some(_) => "<html>".into_response(),
            None => (status, said).into_response(),
        }
    });
    done.await.unwrap()
}

fn refused(status: u16, code: &str) -> Said {
    (status, json!({ "error": { "code": code, "message": format!("It is {code}.") } }))
}

impl Known {
    fn answer(
        &mut self,
        method: &str,
        path: &str,
        query: &BTreeMap<String, String>,
        headers: &HeaderMap,
        body: &Bytes,
    ) -> (u16, String) {
        if headers.get("authorization").is_none_or(|given| given != &format!("Bearer {TOKEN}")) {
            let (status, said) = refused(403, "forbidden");
            return (status, said.to_string());
        }
        assert_eq!(query["teamId"], "team_mine");
        let is_archive = headers.get("content-type").is_some_and(|kind| kind == "application/gzip");
        let json: Value =
            if is_archive || body.is_empty() { Value::Null } else { serde_json::from_slice(body).unwrap() };
        let parts: Vec<_> = path.trim_start_matches('/').split('/').skip(2).collect();
        let (status, said) = match (method, parts.as_slice()) {
            ("POST", []) => self.create(&json),
            ("GET", []) => self.list(query),
            (_, ["sessions", session, what @ ..]) => {
                let folder = headers.get("x-cwd").map(|folder| folder.to_str().unwrap());
                if what == ["cmd"] {
                    return self.command(session, &json);
                }
                self.in_session(session, what, &json, folder, body)
            }
            (_, [name]) => {
                assert_eq!(query["projectId"], PROJECT);
                self.one(method, name, &json, query)
            }
            _ => refused(404, "not_found"),
        };
        (status, said.to_string())
    }

    fn create(&mut self, wanted: &Value) -> Said {
        let name = wanted["name"].as_str().unwrap().to_owned();
        assert_eq!(wanted["projectId"], PROJECT);
        if self.sandboxes.contains_key(&name) {
            return refused(400, "bad_request");
        }
        let mut one = Sandbox {
            folder: tempfile::tempdir().unwrap(),
            status: "running",
            session: 0,
            started: 0,
            lasts: 0,
            next_lasts: 0,
            tags: Value::Null,
            policy: Value::Null,
            next_policy: Value::Null,
            ending: 0,
            processes: Vec::new(),
            made_with: wanted.clone(),
        };
        one.change(wanted);
        one.resume();
        let told = one.told(&name);
        self.sandboxes.insert(name, one);
        (200, told)
    }

    /// Two at a time, so that a list is seldom complete at once.
    fn list(&self, query: &BTreeMap<String, String>) -> Said {
        assert_eq!(query["project"], PROJECT);
        let prefix = query.get("namePrefix").map_or("", String::as_str);
        let after = query.get("cursor").map_or("", String::as_str);
        let fitting =
            self.sandboxes.iter().filter(|(name, _)| name.starts_with(prefix) && name.as_str() > after);
        let page: Vec<_> = fitting.clone().take(2).collect();
        let next = (fitting.count() > 2).then(|| page.last().unwrap().0);
        let told: Vec<_> = page.iter().map(|(name, one)| one.told(name)["sandbox"].take()).collect();
        (200, json!({ "sandboxes": told, "pagination": { "count": told.len(), "next": next } }))
    }

    fn one(&mut self, method: &str, name: &str, json: &Value, query: &BTreeMap<String, String>) -> Said {
        let Some(one) = self.sandboxes.get_mut(name) else { return refused(404, "not_found") };
        match method {
            "DELETE" => {
                assert_eq!(query["deleteOrphanSnapshots"], "true", "or they cost money for ever");
                let told = one.told(name);
                self.sandboxes.remove(name);
                return (200, told);
            }
            "PATCH" => one.change(json),
            _ => {
                if one.status == "stopping" {
                    one.ending -= 1;
                    if one.ending == 0 {
                        one.status = "stopped";
                    }
                }
                if query["resume"] == "true" && one.status != "running" {
                    one.resume();
                }
            }
        }
        (200, one.told(name))
    }

    fn running(&mut self, session: &str) -> Result<&mut Sandbox, Said> {
        let (name, count) = session.trim_start_matches("sess_").rsplit_once('_').unwrap();
        let one = self.sandboxes.get_mut(name).ok_or_else(|| refused(404, "not_found"))?;
        match one.status {
            "running" if one.session.to_string() == count => Ok(one),
            "stopping" => Err(refused(422, "sandbox_stopping")),
            _ => Err(refused(410, "sandbox_stopped")),
        }
    }

    fn in_session(
        &mut self,
        session: &str,
        what: &[&str],
        json: &Value,
        folder: Option<&str>,
        body: &Bytes,
    ) -> Said {
        let ending = self.slow_end;
        let one = match self.running(session) {
            Ok(one) => one,
            Err(refusal) => return refusal,
        };
        match what {
            ["stop"] => {
                one.end();
                one.ending = ending;
                one.status = if ending == 0 { "stopped" } else { "stopping" };
            }
            ["network-policy"] => one.policy = checked(json),
            ["extend-timeout"] => one.lasts += json["duration"].as_i64().unwrap(),
            ["fs", "write"] => unpack(Path::new(folder.unwrap()), body),
            _ => return refused(404, "not_found"),
        }
        (200, json!({ "session": { "id": session } }))
    }

    fn command(&mut self, session: &str, wanted: &Value) -> (u16, String) {
        let one = match self.running(session) {
            Ok(one) => one,
            Err((status, said)) => return (status, said.to_string()),
        };
        let mut command = Command::new(wanted["command"].as_str().unwrap());
        command.args(wanted["args"].as_array().unwrap().iter().map(|one| one.as_str().unwrap()));
        let given = wanted["env"].as_object().unwrap().iter();
        command.env_clear().envs(given.map(|(name, value)| (name, value.as_str().unwrap())));
        command.env("HOME", one.cwd()).env("PATH", std::env::var("PATH").unwrap());
        command.current_dir(wanted["cwd"].as_str().unwrap()).stdin(Stdio::null());
        // In a group, so that all of it ends together.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().unwrap();
        let told = |code: Option<i32>| json!({ "command": { "id": "cmd_1", "exitCode": code } }).to_string();
        if wanted["wait"] == true {
            let code = child.wait().unwrap().code();
            return (200, format!("{}\n{}\n", told(None), told(code)));
        }
        one.processes.push(child);
        (200, told(None))
    }
}

/// With the real program, because it is strict about the format.
fn unpack(folder: &Path, archive: &[u8]) {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), archive).unwrap();
    #[expect(clippy::disallowed_methods, reason = "the server's answer is made in one go")]
    let done = Command::new("tar").arg("-xzf").arg(file.path()).arg("-C").arg(folder).status().unwrap();
    assert!(done.success());
}
