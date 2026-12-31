//! Real programs that listen, and a reader that looks at them.

use std::{process::Stdio, time::Duration};

use huxflux_processes::{Hidden, Identity, MARK, Program, Reader, Root};
use tokio::{
    process::{Child, Command},
    time::{sleep, timeout},
};

pub(crate) const SOON: Duration = Duration::from_secs(20);

/// Listens at each address of its first argument, then runs the rest of its arguments as code.
pub(crate) const SERVER: &str = "
import os, socket, sys, time
def listen(address):
    host, port = address.rsplit(':', 1)
    one = socket.socket(socket.AF_INET6 if ':' in host else socket.AF_INET)
    if ':' in host: one.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
    one.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    one.bind((host, int(port)))
    one.listen()
    return one
kept = [listen(address) for address in sys.argv[1].split(',') if address]
for code in sys.argv[2:]: exec(code)
time.sleep(300)
";

pub(crate) struct Place {
    /// Nobody else on this computer uses it, also no other test.
    pub(crate) mine: String,
    pub(crate) reader: Reader,
}

impl Place {
    pub(crate) fn new() -> Self {
        let mine = format!("test-{}-{:?}", std::process::id(), std::thread::current().id());
        let mine = mine.replace(['(', ')'], "");
        Self { reader: Reader::new(format!("{mine}/")), mine }
    }

    pub(crate) fn mark(&self, who: &str) -> String {
        format!("{}/{who}", self.mine)
    }

    pub(crate) fn start(&self, who: &str, program: &str, arguments: &[&str]) -> Child {
        let mut command = Command::new(program);
        command.args(arguments).env(MARK, self.mark(who)).stdin(Stdio::null());
        command.kill_on_drop(true).spawn().unwrap()
    }

    pub(crate) fn serve(&self, who: &str, addresses: &str, code: &str) -> Child {
        self.start(who, "python3", &["-c", SERVER, addresses, code])
    }

    pub(crate) fn root(&self, who: &str, child: &Child) -> Root {
        let process = Reader::identity(id(child)).unwrap();
        Root { mark: self.mark(who).into(), process, around: 0, limited: false, hidden: Hidden::Nothing }
    }

    pub(crate) fn read(&mut self, roots: &[Root]) -> Vec<Program> {
        self.reader.read(roots).unwrap()
    }

    /// Reads again and again until it is as wanted.
    pub(crate) async fn until(
        &mut self,
        roots: &[Root],
        wanted: impl Fn(&[Program]) -> bool,
    ) -> Vec<Program> {
        let mut last = Vec::new();
        let waiting = async {
            loop {
                last = self.read(roots);
                if wanted(&last) {
                    return;
                }
                sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(SOON, waiting).await;
        assert!(result.is_ok(), "{last:?}");
        last
    }
}

pub(crate) fn numbers(program: &Program) -> Vec<u16> {
    program.ports.iter().map(|port| port.number).collect()
}

pub(crate) fn id(child: &Child) -> u32 {
    child.id().unwrap()
}

pub(crate) async fn until_ended(process: Identity) {
    let waiting = async {
        while Reader::identity(process.pid) == Some(process) {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
}

/// A number that nothing listens at now.
pub(crate) fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}
