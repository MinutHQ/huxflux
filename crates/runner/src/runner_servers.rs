//! The way to a server that somebody started here. What proves whose it is, is checked for each connection.

use std::{net::Ipv4Addr, sync::Arc, time::Duration};

use huxflux_kernel::{Error, Result, WorkspaceId, random};
use huxflux_processes::{Identity, Reader, Way};
use huxflux_protocol::{ConnectServer, FindServer, FoundServer, ShownPlace};
use huxflux_sandbox::{PROXY_PORT, Stream, TOOLS_PORT};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    task::spawn_blocking,
    time::timeout,
};

use crate::{
    runner_processes::{PATIENCE, Processes, name_of},
    runner_starters::Starter,
};

/// An app looks at once, or is somewhere else.
const SHOWN: Duration = Duration::from_secs(15);

/// Nothing is read, and the word opens nothing. It only says where somebody is.
pub(crate) async fn show_place() -> Result<ShownPlace> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let word = format!("{:032x}", u128::from_be_bytes(random::<16>()?));
    let place = ShownPlace { port: listener.local_addr()?.port(), word: word.clone() };
    tokio::spawn(timeout(SHOWN, async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            stream.write_all(word.as_bytes()).await.ok();
        }
    }));
    Ok(place)
}

impl Processes {
    pub(crate) async fn find_server(&self, wanted: FindServer) -> Result<FoundServer> {
        let FindServer { workspace, process, port } = wanted;
        let found = self.inner.read(true).await?;
        let server = found.into_iter().find(|one| {
            one.starter.workspace == workspace
                && name_of(one.program.top) == process
                && one.program.ports.iter().any(|open| open.number == port)
        });
        let server = server.ok_or_else(|| missing(port))?;
        let name = server.described.map(|described| described.name).unwrap_or_default();
        Ok(FoundServer { starter: server.starter.who.to_string(), name })
    }

    /// With limits, nobody else can listen there. Without them, any program can take the port at any moment, so the
    /// system has to say that it still belongs to the same starter.
    pub(crate) async fn connect(&self, wanted: ConnectServer) -> Result<Box<dyn Stream>> {
        let ConnectServer { workspace, starter, port } = wanted;
        let starter = read_starter(workspace, &starter)?;
        // These lead out of there, with what the agent may use.
        if ![PROXY_PORT, TOOLS_PORT].contains(&port) {
            for back in self.inner.ways_back(starter) {
                if let Ok(Some(stream)) = back.connect(port).await {
                    return Ok(stream);
                }
            }
        }
        let found = self.inner.read(false).await?;
        let of_it = found.into_iter().filter(|one| one.starter == starter);
        let members: Vec<_> = of_it.flat_map(|one| one.program.members).collect();
        match here(port, members).await? {
            Some(stream) => Ok(stream),
            None => Err(missing(port)),
        }
    }
}

async fn here(port: u16, members: Vec<Identity>) -> Result<Option<Box<dyn Stream>>> {
    if members.is_empty() {
        return Ok(None);
    }
    let members: Arc<[_]> = members.into();
    let look = || {
        let members = Arc::clone(&members);
        async move { Ok(spawn_blocking(move || Reader::server(port, &members)).await??) }
    };
    let stream = connect_to_same(look).await?;
    Ok(stream.map(|stream| Box::new(stream) as Box<dyn Stream>))
}

/// Looks before and after, because another program could take the port in between.
async fn connect_to_same<F>(look: impl Fn() -> F + Send + Sync) -> Result<Option<TcpStream>>
where
    F: Future<Output = Result<Option<Way>>> + Send,
{
    let Some(before) = look().await? else { return Ok(None) };
    let Ok(Ok(stream)) = timeout(PATIENCE, TcpStream::connect(before.address)).await else { return Ok(None) };
    stream.set_nodelay(true).ok();
    Ok((look().await? == Some(before)).then_some(stream))
}

fn read_starter(workspace: WorkspaceId, who: &str) -> Result<Starter> {
    let invalid = |()| Error::invalid("invalid_input", "Nobody like this can start something.");
    format!("{workspace}/{who}").parse().map_err(invalid)
}

fn missing(port: u16) -> Error {
    let text = format!("Nothing that was started there listens on port {port} now.");
    Error::not_found("server_not_found", text)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_port_that_another_program_takes_while_connecting_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let way = |socket| Some(Way { address: listener.local_addr().unwrap(), socket });
        for (seen, is_connected) in
            [([way(1), way(1)], true), ([way(1), way(2)], false), ([way(1), None], false)]
        {
            let seen = Mutex::new(seen.into_iter());
            let look = || {
                let next = seen.lock().unwrap().next().flatten();
                async move { Ok(next) }
            };
            assert_eq!(connect_to_same(look).await.unwrap().is_some(), is_connected);
        }
    }
}
