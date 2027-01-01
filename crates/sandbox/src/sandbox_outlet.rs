//! The proxy for a browser that can't run inside of our limits. It runs next to them, and this is its only way out.

use std::{
    collections::BTreeSet,
    fmt::Write,
    sync::{Arc, Mutex, PoisonError},
};

use huxflux_kernel::{Result, random};

use crate::{sandbox_door::Door, sandbox_proxy::Proxy, sandbox_rules::Rules};

/// Closes when it is dropped. Its rules are checked as for a restricted process.
pub struct Outlet {
    /// On this computer.
    pub port: u16,
    trial: Arc<Trial>,
    _door: Door,
}

/// An address that only the proxy answers, under every name. So whoever gets there uses the proxy.
pub(crate) struct Trial {
    path: String,
    passed: Mutex<BTreeSet<String>>,
}

impl Trial {
    /// Whether this was meant for nobody else. `head` is that of a request which came the way of a proxy.
    pub(crate) fn is(&self, host: &str, head: Option<&str>) -> bool {
        let is_trial = head.is_some_and(|head| head.starts_with(&format!("GET {} ", self.path)));
        if is_trial {
            self.passed.lock().unwrap_or_else(PoisonError::into_inner).insert(host.into());
        }
        is_trial
    }
}

impl Outlet {
    pub async fn open(rules: Rules) -> Result<Self> {
        let mut path = String::from("/");
        for byte in random::<16>()? {
            write!(path, "{byte:02x}").ok();
        }
        let trial = Arc::new(Trial { path, passed: Mutex::default() });
        let proxy = Proxy { rules, opener: None, trial: Some(Arc::clone(&trial)) };
        let door = Door::at_a_port(Arc::new(proxy)).await?;
        Ok(Self { port: door.port().unwrap_or_default(), trial, _door: door })
    }

    /// Where a program has to go to show that it uses this. The second is one of those that programs like to reach
    /// without a proxy, and is this port itself.
    pub fn trials(&self) -> [String; 2] {
        let path = &self.trial.path;
        [format!("http://trial.invalid{path}"), format!("http://127.0.0.1:{}{path}", self.port)]
    }

    /// Whether both came by here, and not another way.
    pub fn is_used(&self) -> bool {
        let passed = self.trial.passed.lock().unwrap_or_else(PoisonError::into_inner);
        ["trial.invalid", "127.0.0.1"].iter().all(|host| passed.contains(*host))
    }
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    use super::*;

    async fn ask(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn only_who_goes_through_it_everywhere_passes_the_trial() {
        let outlet = Outlet::open(Rules::default()).await.unwrap();
        let [elsewhere, here] = outlet.trials();
        assert!(ask(outlet.port, &elsewhere).await.starts_with("HTTP/1.1 200"));
        // How a program asks that leaves out the proxy for this computer.
        let path = here.split_once(&outlet.port.to_string()).unwrap().1;
        assert!(ask(outlet.port, path).await.starts_with("HTTP/1.1 400"));
        assert!(!outlet.is_used());
        assert!(ask(outlet.port, &format!("{here}x")).await.starts_with("HTTP/1.1 403"));
        assert!(!outlet.is_used());
        assert!(ask(outlet.port, &here).await.starts_with("HTTP/1.1 200"));
        assert!(outlet.is_used());
    }
}
