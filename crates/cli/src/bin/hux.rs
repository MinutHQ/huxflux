//! The `hux` command, which the runner puts on an agent's path.

use std::{
    env::{args, var_os},
    io::{stderr, stdin, stdout},
    path::Path,
    process::ExitCode,
};

use huxflux_hux::{SOCKET, Terminal, run};

fn main() -> std::io::Result<ExitCode> {
    let socket = var_os(SOCKET);
    let mut terminal =
        Terminal { input: &mut stdin().lock(), output: &mut stdout().lock(), problems: &mut stderr().lock() };
    let code = run(args().skip(1).collect(), socket.as_deref().map(Path::new), &mut terminal)?;
    Ok(ExitCode::from(code))
}
