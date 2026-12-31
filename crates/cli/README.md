# cli

The `huxflux` program, and [`hux`](../hux), which is only for agents. Keep both in one folder.

| Command | What it does |
|---|---|
| `huxflux` | Starts the hub and a runner on this computer, and starts them again if they fail |
| `huxflux hub` | Only the hub |
| `huxflux runner --hub <URL> --code <code>` | Only the runner. The code is needed the first time. |
| `huxflux pair machine`, `huxflux pair client` | Prints a code that adds a machine or an app |
| `huxflux import` | Shows what would come here from the earlier version of Huxflux on this computer. With `--yes`, it [imports](../importer/README.md) that. |
| `huxflux forget-secrets` | For when `hub.key` is lost. Deletes the saved [passwords and keys](../store/README.md#secrets), and nothing else. |
| `huxflux openapi` | Prints the description of the API |

## Settings

Arguments go before environment variables, and those before `settings.json` in the home folder, `~/.huxflux`. This is the only crate that reads the environment, once at the start.

```json
{
  "listen": "127.0.0.1:4380",
  "programs": { "claude": "/opt/claude" },
  "harnesses": [],
  "files": { "max_file_mb": 256, "max_total_gb": 20 }
}
```

`browser` and `browser_driver` are explained in [pages](../pages/README.md#what-has-to-be-installed).

## Rules

- **The hub and the runner are separate processes,** so agents continue while the hub restarts.
- **No process stays behind.** Both stop when their standard input closes, also if the main process was killed.
- **The runner never gives up on the hub.** It tries again after 0.1 seconds at first and 30 seconds at most.
- **A machine's token goes only to the hub it came from,** and the token for this computer never leaves it.

## Tests

`tests/restarts.rs` kills real processes in the middle of a turn. `tests/budgets.rs` measures the performance budgets and is run by hand:

```
cargo test --release -p huxflux-cli --test all -- budgets --ignored --nocapture
```

## Not here yet

Starting with the computer, updating itself, and running without a terminal.
