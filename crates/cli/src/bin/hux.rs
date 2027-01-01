//! The `hux` command, which the runner puts on an agent's path.

use std::{
    env::{args, var_os},
    io::{stderr, stdin, stdout},
    path::Path,
    process::ExitCode,
};

use huxflux_hux::{
    INSIDE, KEYCHAIN_SOCKET, SOCKET, Terminal, is_for_keychain, is_from_chrome, run, run_for_chrome,
    run_for_keychain, run_inside,
};

fn main() -> std::io::Result<ExitCode> {
    if let Some(plan) = var_os(INSIDE) {
        return run_inside(&plan.to_string_lossy()).map(ExitCode::from);
    }
    let arguments: Vec<_> = args().collect();
    if let [program, rest @ ..] = arguments.as_slice()
        && is_from_chrome(rest.first().map(String::as_str))
    {
        return run_for_chrome(Path::new(program), stdin().lock(), stdout()).map(|()| ExitCode::SUCCESS);
    }
    let mut terminal =
        Terminal { input: &mut stdin().lock(), output: &mut stdout().lock(), problems: &mut stderr().lock() };
    if let [program, rest @ ..] = arguments.as_slice()
        && is_for_keychain(program)
    {
        let socket = var_os(KEYCHAIN_SOCKET);
        return run_for_keychain(rest, socket.as_deref().map(Path::new), &mut terminal).map(ExitCode::from);
    }
    let socket = var_os(SOCKET);
    let code = run(arguments.into_iter().skip(1).collect(), socket.as_deref().map(Path::new), &mut terminal)?;
    Ok(ExitCode::from(code))
}
