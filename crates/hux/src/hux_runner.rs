//! Asks the runner through the agent's own socket: one line of JSON each way, with messages of MCP.

use std::path::Path;

use serde_json::{Value, json};

pub(crate) struct Runner<'a> {
    socket: &'a Path,
}

impl<'a> Runner<'a> {
    pub(crate) fn at(socket: Option<&'a Path>) -> Result<Self, String> {
        let missing = "`hux` is for agents that Huxflux runs, and works only in their shell.";
        socket.map(|socket| Self { socket }).ok_or_else(|| missing.into())
    }

    pub(crate) fn ask(&self, method: &str, params: &Value) -> Result<Value, String> {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let line = exchange(self.socket, &format!("{request}\n"))
            .map_err(|error| format!("Huxflux can't be reached from here: {error}"))?;
        let mut answer: Value = serde_json::from_str(&line)
            .map_err(|_| "Huxflux closed the connection. Check whether it was done before you try again.")?;
        match (answer.get_mut("result").map(Value::take), answer.pointer("/error/message")) {
            (Some(result), _) => Ok(result),
            (None, Some(Value::String(message))) => Err(message.clone()),
            _ => Err("Huxflux gave an answer that this version of `hux` doesn't understand.".into()),
        }
    }
}

#[cfg(unix)]
pub(crate) fn exchange(socket: &Path, line: &str) -> std::io::Result<String> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_mins(2)))?;
    stream.write_all(line.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    Ok(answer)
}

#[cfg(not(unix))]
pub(crate) fn exchange(_: &Path, _: &str) -> std::io::Result<String> {
    Err(std::io::Error::other("this system isn't supported yet"))
}
